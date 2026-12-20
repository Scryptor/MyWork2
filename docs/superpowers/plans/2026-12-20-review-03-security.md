# Этап 3. Безопасность

> После этапа сервер мастерской ровно работает под посторонней нагрузкой, данные клиентов видны по одному правилу на всех экранах, а ключ подписи обновлений отделён от сборки. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- В каждой задаче указано, нужен ли для проявления вход в программу. Без входа проявляются 3.1, 3.2 и 3.3: на доступном из интернета VPS они важнее остальных.
- Сообщения коммитов, имена тестов и комментарии описывают, что стало лучше. Готовые сообщения даны в задачах.
- Описание этапа открыто, поэтому не оставляйте правки надолго без выпуска. Сам выпуск делает владелец отдельной командой.

### 3.1. Адрес возврата после входа

**Важность:** мелкая · **Зависит от:** — · **Вход в программу:** не нужен, достаточно открыть неудачно составленную ссылку на страницу входа · **Находки:** ui-api-app-b-04

**Где:** `apps/ui/src/lib/app/login.ts:7-17` (`safeNext`); используют `apps/ui/src/routes/login/+page.svelte:40-45` (`goToNext`) и `apps/ui/src/routes/login/+page.ts:17` (`load`).

**Что не так.** `safeNext` проверяет исходную строку, а возвращает путь после нормализации в `new URL()`. Нормализация убирает сегменты `.` и `..`, и путь может начаться с двух косых черт. Такую строку браузер понимает как адрес другого сайта. В режиме без входа страница сразу уходит туда. При включённом входе пароль принят, но под ним показана общая ошибка, и повторный вход по той же ссылке не помогает.

**Решение.** В `safeNext` после `new URL()` возвращать `HOME` и тогда, когда `url.pathname.startsWith('//')`. Проверку исходной строки оставить. Вызывающие места не менять: обоим хватает `safeNext`.

- [x] Тест: `apps/ui/src/lib/app/login.test.ts`, случай `anything else goes to /orders`. Добавить два значения, у которых путь начинается с двух косых только после нормализации: одно с сегментом `.`, другое с `..`, хост `example.com`. Ожидается `/orders`. До исправления возвращается путь с двумя косыми.
- [x] Исправление в `safeNext`, в описании функции упомянуть проверку после нормализации.
- [x] Проверки: из `apps/ui` — `npx vitest run src/lib/app/login.test.ts`.
- [x] Коммит: `Возвращать после входа только на страницы программы`

**Готово, когда** любой адрес, который после разбора не является путём программы, ведёт на `/orders`, а обычный возврат на `/orders/15#history` работает как раньше.

### 3.2. Ограничитель попыток под нагрузкой

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** не нужен · **Находки:** api-core-03, x-sec-web-03

**Где:** `crates/mw-api/src/limiter.rs:97-127` (`LoginLimiter::begin`), `crates/mw-api/src/limiter.rs:11-12` (`PRUNE_THRESHOLD`); используют `crates/mw-api/src/routes/auth.rs:34-51` (`begin_attempt`) и `crates/mw-api/src/routes/mobile.rs:73-88` (обмен кода телефона).

**Что не так.** Когда записей больше 10 000, каждый новый ключ запускает обход всей таблицы под синхронным замком. Если все записи моложе 15 минут, обход ничего не удаляет и повторяется на следующем же ключе. Вход, смена пароля и обмен кода телефона ждут друг друга, а занятые потоки tokio задерживают и остальные запросы.

**Решение.**

- Под замком хранить вместо `HashMap` структуру `Entries { map, pruned_at: Option<DateTime<Utc>> }`.
- Обходить таблицу, только если записей больше `PRUNE_THRESHOLD`, ключ новый и с прошлого обхода прошло не меньше `PRUNE_INTERVAL_SECS = 60` секунд. Разницу брать по модулю, чтобы перевод часов назад не отключил очистку. `pruned_at` обновлять при каждом обходе, даже безрезультатном.
- Время — то же `now`, что приходит в `begin`.

Жёсткий предел числа записей не вводить. Одна находка предлагала отвечать новым ключам 429 при переполнении, но тогда не вошли бы и сотрудники. Рост уже ограничен: запись логина остаётся после начала проверки пароля, а их одновременно идёт не больше `MAX_CONCURRENT_PASSWORD_HASHES` (4). Очистка освобождает только память: допуск и блокировка каждого ключа считаются по его собственной записи, поэтому пропущенный обход никому не отказывает.

**Не менять:** окно, пределы 5 и 20, учёт попытки при допуске и ключ по подсети `/64`.

- [x] Тест: модуль `tests` в `crates/mw-api/src/limiter.rs`, `pruning_runs_at_most_once_a_minute`. Заполнить 10 001 ключом при окне 15 минут. После первой очистки добавить ещё 1000 ключей через 59 секунд. Контрольная запись, срок которой уже истёк, должна сохраниться до следующего прохода через минуту. Через 15 мин 30 с проверить удаление всей первой партии.
- [x] Исправление. `expired_entries_are_pruned` проходит без изменений.
- [x] Проверки: `cargo test -p mw-api --lib limiter`, `cargo test -p mw-api --test auth`.
- [x] Коммит: `Очищать ограничитель попыток входа не чаще раза в минуту`

**Готово, когда** стоимость входа не растёт с числом накопленных записей, а истёкшие записи по-прежнему удаляются.

### 3.3. Журнал поддержки не вытесняется отказами

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** не нужен · **Находки:** api-core-02, x-sec-web-04

**Где:** `crates/mw-api/src/support.rs:83-158` (`record`, `append`), `crates/mw-api/src/support.rs:48-61` (`archive`), `crates/mw-api/src/support_store.rs:14-82` (`Archive`, `rotate`), `crates/mw-api/src/middleware.rs:17-59` (`request_log`), `docs/mobile.md:151-153`.

**Что не так.** Серверный журнал — кольцо из 20 файлов по 1 МиБ. В него попадает каждый неуспешный ответ, в том числе 401 и 429 клиентам, которые не вошли. Частота не ограничена. Поток таких ответов вытесняет записи о настоящих сбоях, и администратор не находит вчерашнюю ошибку 500 по номеру запроса.

**Решение.** Хранить отказы до входа в отдельном небольшом кольце. Это надёжнее свёртки в памяти из JSON: не нужны таймер, предел числа ключей и сброс при остановке, а номер запроса каждой записи сохраняется.

- `Archive::with_parts(dir: PathBuf, parts: usize)`; `Archive::new(dir)` вызывает его с `PARTS`. `rotate`, `prepare` и `read` используют `self.parts`.
- В `support.rs` — `pub(crate) struct Journal { events: Archive, refusals: Archive, rate: Mutex<RefusalRate> }`. `events` — прежняя папка `support-server` (20 частей), `refusals` — `support-server/refusals` (2 части). `archive(&Core)`, `AppState.support` и состояние `guard_database_access` переходят на `Arc<Journal>`. `Journal::read(now)` возвращает записи обоих колец, сначала `refusals`, затем `events`: `diagnostics` берёт последнюю запись с нужным номером, и отказ с повторённым номером не заслонит сбой.
- В `refusals` идут ответы, для которых сотрудник не определён (`Participant` пуст) и выполнено одно из условий: статус 4xx или ответ дал защитный слой (`Interrupted`: занятая база, тайм-аут). Ошибки 5xx от обработчика и всё, что получил вошедший сотрудник, остаются в `events`.
- Маршруты телефона и выдача билета подписки проверяют токен сами и `Participant` не заполняют. Их отказы 4xx тоже идут в `refusals`, по номеру запроса они находятся как прежде.
- `Participant` создаёт `request_log` и кладёт в `extensions`. `record` берёт готовый, а если его нет — создаёт сам. Так тайм-аут запроса вошедшего сотрудника попадёт в `events`.
- В `refusals` не больше `REFUSALS_PER_MINUTE = 300` записей за календарную минуту `Core::now_utc()`. Сверх предела на диск не пишем, только считаем. К первой записи следующей минуты добавить строку «До этой записи пропущено отказов без входа: N».

**Не менять:** формат строк, срок 7 суток, права на `POST /api/v1/support/diagnostics`, журнал настольной программы (`apps/desktop/src-tauri/src/support.rs` остаётся на `Archive::new`).

- [x] Тест: `crates/mw-api/tests/logging.rs`, функция `refusals_before_sign_in_are_kept_apart`, вызвать из единственного `#[tokio::test]` файла. Получить ошибку 500 с известным номером, как в `server_diagnostics_require_current_permissions_and_selected_requests`. Отправить 400 запросов `GET /api/v1/orders` без токена при неподвижных часах. В `support-server/events-*.jsonl` нет строк с «HTTP 401», в `support-server/refusals` ровно 300 записей. Сдвинуть часы на минуту, отправить ещё один: в его записи «пропущено отказов без входа: 100». `diagnostics` находит и ошибку 500, и первый отказ.
- [x] Тест: `crates/mw-api/src/support_store.rs`, `parts_limit_the_archive` — `with_parts(dir, 2)` после записи 5 МиБ занимает не больше 2 МиБ, последняя запись на месте.
- [x] Исправление: `Archive::with_parts`, `Journal`, выбор кольца, предел за минуту.
- [x] `docs/mobile.md`: отказы до входа хранятся отдельно и занимают на сервере до 2 МиБ сверх 20 МиБ.
- [x] Проверки: `cargo test -p mw-api --lib support_store`, `cargo test -p mw-api --lib middleware` (тест `journal_includes_handler_deadline_and_early_database_refusal` читает через `Journal::read`), `cargo test -p mw-api --test logging`.
- [x] Коммит: `Хранить записи о неудачных входах отдельно от сбоев сервера`

**Готово, когда** любое число отказов до входа не удаляет из журнала ни одной записи о сбое обработчика или запросе, для которого определён сотрудник.

### 3.4. Память при разборе фотографий

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** нужен, с правом `orders_create`, `orders_edit` или `stock_edit` · **Находки:** x-performance-01, x-sec-files-01

**Где:** `crates/mw-core/src/attachments/photo.rs:14-17, 88-183` (`flatten`, `decode_heic`, `decode_photo`, `process_photo`), `crates/mw-core/src/attachments/store.rs:34-57` (`write_thumbnail`), `crates/mw-core/src/attachments/mod.rs:237-244, 384-441` (`attachment_file`, `prepare_and_write`, `write_upload`), `crates/mw-core/src/core.rs:99-105`. Вызовы `prepare_and_write` и `write_upload`: `crates/mw-core/src/attachments/mod.rs:510`, `crates/mw-core/src/attachments/drafts.rs:74`, `crates/mw-core/src/attachments/clients.rs:58`, `crates/mw-core/src/stock/photos.rs:95`, `crates/mw-core/src/mobile.rs:464`.

**Что не так.**

- Число одновременных разборов ограничено только пулом потоков Tokio, хотя для паролей, печати и выгрузок есть `BlockingGate`.
- На один снимок приходится несколько буферов сразу: исходный кадр, копия в `flatten`, повёрнутая копия и промежуточный буфер `f32` в `resize`.
- `MAX_DECODE_ALLOC` для основных форматов не действует: `ImageReader::into_decoder()` крейта `image` 0.25.10 не сверяет с пределом размер готового кадра (это делает только `decode()`).

Несколько крупных снимков одновременно или первое открытие перенесённого заказа с десятком фото могут исчерпать память небольшого VPS.

**Решение.**

1. Ограничитель. В `Core` добавить `photo_gate: BlockingGate::new(MAX_CONCURRENT_PHOTOS, "сбой обработки фото")`, `MAX_CONCURRENT_PHOTOS = 2` в `attachments/mod.rs`. `prepare_and_write` и `write_upload` первым аргументом принимают `gate: &BlockingGate` и выполняют всю блокирующую часть в `gate.run`. Через него идут и файлы клиентов: путь записи остаётся один.
2. Миниатюры. `write_thumbnail` в `attachment_file` тоже вызывать через `photo_gate`. Первым действием внутри задания проверить, что `target` уже существует, и тогда завершиться успешно: запись атомарна, готовый файл всегда целый. В `write_thumbnail` задать `Limits` с `max_alloc = MAX_DECODE_ALLOC`.
3. Предел кадра. `MAX_DECODE_ALLOC` для JPEG, PNG, WebP, GIF и BMP — 384 МиБ. После `into_decoder()` сравнить с ним `decoder.total_bytes()`, при превышении вернуть `PhotoError::TooLarge`. Снимок 108 Мп проходит: 12 000 × 9 000 — 324 МБ при пределе 402 МБ. `MAX_DECODE_SIDE` поднять с 12 000 до 12 288: часть телефонов пишет 108 Мп как 12 032 × 9 024 (326 МБ), и сейчас такой снимок отклоняется по стороне. Снимки 200 Мп не проходят по стороне и сейчас. Для HEIC оставить прежние 512 МиБ и 12 000 отдельными константами: кадр там уменьшается при чтении, а предел стороны закрепляет `too-wide.heic` (12 002 точки).
4. Порядок в `process_photo`: прочитать → `flatten` → уменьшить → повернуть по EXIF. Рамка 2560 × 2560 квадратная, поэтому размер результата прежний, а повёрнутая копия мала. Общее чтение вынести в `decode_unrotated(bytes) -> Result<(DynamicImage, Orientation), PhotoError>`. `decode_photo` остаётся для `checklist_crop` и возвращает полный повёрнутый кадр.
5. Копии. В `flatten` использовать `into_rgba8()`. При длинной стороне больше `2 * MAX_SIDE` уменьшать через `thumbnail(MAX_SIDE, MAX_SIDE)`, иначе прежним `resize` с `Triangle`: у `thumbnail` нет промежуточного буфера, но при близких размерах он хуже по качеству.

**Не менять:** семафор загрузок в `crates/mw-core/src/mobile.rs:149` (он отказывает до приёма байтов), качество JPEG, размеры результата, разбор логотипа.

- [x] Тест: `crates/mw-core/tests/attachments_upload.rs`, `photo_over_memory_limit_is_refused`. Заголовок BMP 24 бит 12 000 × 12 000 без данных пикселей даёт `Err(PhotoError::TooLarge)`. Сейчас — `Broken`, уже после выделения памяти под кадр. Такой же заголовок 12 032 × 9 024 даёт `Broken`, а не `TooLarge`: пределы этот кадр пропускают, не хватает только данных.
- [x] Тест: новый модуль `tests` в `crates/mw-core/src/attachments/mod.rs`, `photo_work_waits_for_the_gate`, через `all_backends()`. Занять оба места `photo_gate` заданиями, которые ждут сообщения из канала. `add_draft_attachment` с маленьким JPEG и `attachment_file(.., Thumb)` для фото без `thumb_path` не завершаются за 200 мс. Пока второй запрос ждёт, положить готовую миниатюру на место `target`. После освобождения мест обе операции успешны, файл миниатюры не перезаписан.
- [x] Исправление: ограничитель и миниатюры (пункты 1 и 2).
- [x] Исправление: предел кадра, порядок и копии (пункты 3–5).
- [x] Проверки: `cargo test -p mw-core --lib attachments`, `cargo test -p mw-core --test attachments_upload --test attachments --test stock_photos --test mobile --test checklists`. Существующие проверки поворота, белого фона и размеров проходят без изменения ожиданий.
- [x] Коммит: `Обрабатывать не больше двух фото одновременно и экономнее расходовать память`

**Готово, когда** сервер разбирает не больше двух изображений сразу, кадр больше 384 МиБ отклоняется до выделения памяти, а обычные фото выглядят как раньше.

### 3.5. Запросы без срока

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** нужен, подойдёт любая роль · **Находки:** x-sec-web-01

**Где:** `crates/mw-api/src/middleware.rs:145-179` (`with_timeout`, `UNTIMED_LEGACY_CHECK`, `UNTIMED_RESTORE_CHECK`), `crates/mw-api/src/lib.rs:278` (`router`).

**Что не так.** Проверка папки MyWork 2 и запрос восстановления копии выполняются без срока. Комментарий обещает это только для сервера на этом же компьютере, но слой `with_timeout` про `loopback` не знает. На сетевом хосте и VPS оба маршрута всегда отвечают 403, однако тело запроса читается до отказа и без срока. Всё это время удерживается доступ к базе, и замена базы, подготовка обновления и перенос на VPS отвечают «База занята».

**Решение.** `with_timeout(router, limit, loopback: bool)`: исключение для двух маршрутов действует только при `loopback == true`. В `router` передать `config.loopback()`. На остальных серверах оба маршрута получают обычный `REQUEST_TIMEOUT`. Задача 8.5 позже добавит к этой же функции срок простоя, параметр `loopback` при этом остаётся. Порядок извлечения тела и проверки прав в обработчиках не трогать: на loopback-сервере к нему обращаются только программы этого компьютера, а на сетевом хватает срока.

**Не менять:** 24 часа для `POST /api/v1/orders/{id}/files` — там срок стоит на каждый блок данных.

- [x] Тест: модуль `tests` в `crates/mw-api/src/middleware.rs`, `a_network_server_limits_every_request`: при `loopback = false` медленные `POST` на оба маршрута отвечают 503 `timeout`. До исправления — 200. Рядом `checking_a_legacy_folder_or_restore_is_not_limited_in_time` вызывает слой с `true` и проходит с прежними ожиданиями. Тест через весь роутер с остановленными часами не делать: пул БД сам использует таймеры Tokio.
- [x] Исправление, остальным вызовам в тестах передать `false`.
- [x] Проверки: `cargo test -p mw-api --lib middleware`, `cargo test -p mw-api --test backups --test legacy_import`.
- [x] Коммит: `Ограничить время всех запросов к сетевому серверу`

**Готово, когда** на сетевом сервере нет запросов без срока, а долгая проверка папки и копии на своём компьютере по-прежнему не обрывается.

### 3.6. Билеты скачивания

**Важность:** мелкая · **Зависит от:** — · **Вход в программу:** нужен, подойдёт любая роль · **Находки:** api-routes-a-03, api-routes-a-01

**Где:** `crates/mw-api/src/routes/folders.rs:106-174` (`Download`, `Downloads`, `prepare_download`, `download`), `crates/mw-api/src/routes/order_events.rs:22-73` (`Ticket`, `Tickets`, `ticket`), `crates/mw-api/src/state.rs:99-100` (`AppState`), `crates/mw-api/src/auth.rs:40-60` (`CurrentActor`).

**Что не так.**

- Предел 1024 ожидающих билета общий на сервер. Один сотрудник может занять его целиком, и остальные 30 секунд получают «Слишком много ожидающих скачиваний». Билеты подписки на события устроены так же: общий предел 1024, и при его исчерпании у остальных перестают обновляться списки.
- Правило «токен или режим без входа на своём компьютере» записано второй раз в `download`. Копия не сообщает журналу, кто скачивал, поэтому неудачное скачивание записано без имени сотрудника.

**Решение.**

- Новый модуль `crates/mw-api/src/tickets.rs`: `pub(crate) struct Tickets<T>(Mutex<VecDeque<Ticket<T>>>)`, где запись хранит ключ, `owner: Option<i64>`, срок и значение `T`. Методы `issue(&self, key: String, owner: Option<i64>, value: T, now: DateTime<Utc>) -> Result<(), CoreError>` и `take(&self, key: &str, now: DateTime<Utc>) -> Option<T>`. Очередь хранит порядок выдачи, при 1024 записях хватает прохода по ней. `Default` написать вручную, без условия `T: Default`.
- В модуле — срок 30 секунд, общий предел 1024 и `TICKETS_PER_USER = 16`. Если у владельца уже 16 билетов, удалить самый старый его билет и выдать новый. При общем пределе — `Unavailable` с одним текстом «Слишком много ожидающих запросов. Повторите через полминуты».
- `AppState.downloads` — `Arc<Tickets<Download>>` (`token`, `order_id`, `name`), `AppState.order_tickets` — `Arc<Tickets<String>>` с токеном сеанса. Прежние `Downloads`, `Ticket` и `Tickets` удалить. `owner` — `actor.user_id()`, `None` — режим без входа. Вид ключей прежний: UUID и `mw.orders.<UUID>`.
- Вкладка, чей билет подписки вытеснен, подключится сама: `order-events.ts` повторяет запрос билета после отказа. Подписка по-прежнему требует токен и без входа не выдаётся, `actor_for_token` там не использовать.
- В `crates/mw-api/src/auth.rs` — `pub(crate) async fn actor_for_token(state: &AppState, token: Option<&str>) -> Result<Actor, ApiError>` с правилом из `CurrentActor`. Её вызывают `CurrentActor::from_request_parts` и `download`.
- `download` получает `Option<Extension<Participant>>` и после проверки вызывает `participant.authenticated(&actor)`.

**Не менять:** одноразовость, повторную проверку сеанса при скачивании и проверку прав в `support::diagnostics`.

- [x] Тест: `crates/mw-api/tests/attachments.rs`, `download_tickets_are_limited_per_user`. Второй сотрудник получает билет, затем администратор — 17. Первый билет администратора даёт 401, семнадцатый и билет второго сотрудника — 200. До исправления первый билет тоже даёт 200.
- [x] Тест: `crates/mw-api/tests/order_events.rs`, в `only_signed_in_readers_receive_intake_notifications_until_logout` после проверки просроченного билета: билет `master`, затем 17 билетов `receiver`. Подключение по первому билету `receiver` отклонено, по семнадцатому и по билету `master` открыто. До исправления первый тоже подходит.
- [x] Тест: `crates/mw-api/tests/attachments.rs`, `failed_download_names_the_user_in_the_journal`. Выдать билет, удалить файл, скачать: в `POST /api/v1/support/diagnostics` по номеру этого запроса есть «Сотрудник admin». Сейчас имени нет.
- [x] Тест: там же `open_mode_ticket_stops_after_sign_in_is_enabled` на `Listen::Loopback`. Билет выдан без входа, затем создан администратор: скачивание отвечает 401. Он проходит и сейчас — закрепляет общее правило.
- [x] Исправление: `tickets.rs` и оба маршрута, затем `actor_for_token`.
- [x] Проверки: `cargo test -p mw-api --test attachments --test order_events --test auth --test logging`.
- [x] Коммит: `Считать одноразовые билеты отдельно для каждого сотрудника`

**Готово, когда** скачивания и подписки одного сотрудника не мешают другим, а правило входа записано в одном месте.

### 3.7. Доступ к карточке клиента

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** нужен, подойдёт роль без прав на клиентов · **Находки:** core-clients-02, x-authz-matrix-01

**Где:** `crates/mw-core/src/clients.rs:43-87, 557-590, 667, 722` (`Client`, `get_client`, `update_client`), `crates/mw-core/src/clients_merge.rs:289` (`merge_clients`), `crates/mw-core/src/orders/list/sorting.rs:24-26` (`client_access`), `crates/mw-core/src/audit.rs:88-122` (`AuditEntry::for_reader`), `crates/mw-core/src/documents.rs:879`, `crates/mw-core/src/documents/checklist.rs:109`, `crates/mw-api/src/routes/clients.rs:94-109`. Интерфейс: `apps/ui/src/lib/clients/ClientFields.svelte:220-250`, `apps/ui/src/lib/clients/merge.ts`, `apps/ui/src/lib/clients/MergeDialog.svelte:59-92`.

**Что не так.** Список заказов показывает адрес и источник клиента только с правом `clients_view` или `orders_create` (спецификация `docs/superpowers/specs/2026-12-17-order-list-columns-design.md`). Карточка клиента и ответ на его изменение отдают эти поля и заметку любому сотруднику. В истории клиента видны новые значения полей. Кассир без прав на клиентов не видит адрес в списке, но получает его в карточке.

**Решение.** Карточку не закрывать: ФИО, телефоны, скидка и отметка чёрного списка нужны в заказе каждому. Скрывать только поля справочника.

- `client_access(actor)` перенести в `crates/mw-core/src/clients.rs` как `pub(crate)`, в списке заказов использовать её же.
- `Client.address`, `Client.source`, `Client.note` — `Option<String>` с `#[schema(required = true)]`. `None` значит «нет права видеть», пустая строка — «не заполнено». `from_parts` всегда даёт `Some`.
- `Client::visible_to(self, actor: &Actor) -> Client` заменяет три поля на `None` без `client_access`. Вызывать в `get_client`, один раз перед возвратом `update_client` (`update_client_in` не менять: ей пользуется и замена источника из справочника) и в `merge_clients`. Списки, подсказки и `merged_client` уже требуют это право.
- `pub(crate) async fn load_client(&self, id: i64) -> Result<Client, CoreError>` без скрытия — для печати в `documents.rs` и `documents/checklist.rs`.
- `AuditEntry::for_reader`: без `client_access` и без `audit_view` у `client.updated` убрать из `details` ключи `address`, `source`, `note`, у `client.merged` обнулить `details`. Сводки содержат только имена полей, их не менять.
- Интерфейс: поле со значением `null` не показывать и не отправлять. В `ClientFields.svelte` — условие вокруг трёх полей. `MergeClient` в `merge.ts` требует строки. Если сервер вернул `null`, `MergeDialog` показывает в `loadError` новый текст «Нет доступа к данным клиентов», форму объединения не открывает. Остальные места покажет проверка типов.

**Не менять:** печатные документы (адрес в акте нужен независимо от роли), права на изменение клиента, поиск.

**Решение владельца:** какие поля скрывать сотруднику без прав `clients_view` и `orders_create`? По умолчанию: адрес, источник и заметку. Для первых двух правило утверждено, заметку так же закрывает индекс поиска (`crates/mw-core/src/search_index.rs:47-49`), и в карточке заказа её нет. Сохранённые данные не меняются.

- [x] Тест: `crates/mw-core/tests/clients.rs`, `directory_fields_follow_client_rights`. Клиент с адресом, источником и заметкой. Для `actor_with(&[Permission::Cash])` `get_client` даёт три `None`, ФИО и телефоны на месте. С `[ClientsView]` и с `[OrdersCreate]` — `Some` с исходными значениями. Для `[OrdersEdit]` `update_client` с пустой правкой тоже даёт три `None`.
- [x] Тест: там же `client_history_hides_directory_fields`. После смены адреса `list_audit` с `client_id` для `[Cash]` содержит запись `client.updated` без ключа `address`, для `[ClientsView]` — с ним.
- [x] Тест: `crates/mw-core/tests/documents.rs`, `document_keeps_client_address_for_any_role`: акт для роли `[OrdersEdit]` содержит адрес.
- [x] Исправление ядра, затем контракт: `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`. В описании `GET /api/v1/clients/{id}` указать, когда поля равны `null`.
- [x] Интерфейс и тесты: `ClientFields.test.ts` — при `address: null` поля «Адрес» нет; `merge.test.ts` — клиент с `null` не превращается в `MergeClient`.
- [x] В спецификации 2026-12-17 дополнить пункт о правах: правило действует также для карточки и истории клиента и для заметки.
- [x] Проверки: `cargo test -p mw-core --test clients --test clients_merge --test audit --test dictionary_rewrite --test documents --test orders_list`, `cargo test -p mw-api --test clients --test audit`, из `apps/ui` — `npx vitest run src/lib/clients src/lib/intake src/lib/app` и `npm run check`.
- [x] Коммит: `Показывать адрес, источник и заметку клиента по правам справочника`

**Готово, когда** сотрудник без прав на клиентов видит в карточке заказа имя и телефон, но не получает адрес, источник и заметку ни одним запросом к клиенту или его истории.

### 3.8. Права ролей при импорте MyWork 2

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** нужен, проявляется после переноса у сотрудников с ролью «Без прав» · **Находки:** legacy-convert-a-02, legacy-convert-a-04

**Где:** `crates/mw-legacy/src/convert/access.rs:19-48` (`FLAG_PERMISSIONS`), `crates/mw-legacy/src/convert/access.rs:183-196` (`no_rights_role`), `crates/mw-legacy/src/convert/access.rs:289-343` (`convert_access`, `grant_users_manage`), `apps/ui/src/lib/i18n/ru.ts:250-254`.

**Что не так.**

- Если после переноса некому управлять пользователями, право получает роль первого из них. Когда это служебная роль «Без прав», его получают все, чья группа в старой базе удалена. Отчёт при этом сообщает и «выдана роль без прав», и «право выдано роли „Без прав“».
- Соответствие флагов групп и прав почти не проверено: группа «Админы» включает всё, поэтому перестановка двух прав склада или клиентов не уронит ни одного теста.

**Решение.**

- `grant_users_manage(roles: &mut Roles, users: &mut [ImportedUser], w: &mut Warnings)`. Если роль первого кандидата — та, что лежит в `roles.by_group` под ключом `-1`, её не менять. Создать роль `free_name("Управление пользователями", &mut roles.taken)` с правами `users_manage` и `audit_view` и назначить только этому пользователю.
- В предупреждении `users_manage_granted` ключом остаётся имя роли, получившей право. Текст называет логин пользователя и новую роль, совет про `create-admin` сохраняется.
- Обычной роли первого пользователя право выдавать по-прежнему: так решено в плане импорта. Совсем не выдавать нельзя — `validate_bundle` в `crates/mw-core/src/import/write.rs` отклонит перенос.
- В `ru.ts` в пояснении `users_manage_granted` добавить, что право может получить отдельная новая роль одного пользователя.
- `FLAG_PERMISSIONS` не менять, добавить только тест.

**Не менять:** уже перенесённые базы. Права роли могли настроить вручную, поэтому миграции нет. В журнале этапа напомнить владельцу открыть «Настройки → Роли» и проверить роль «Без прав» в своей базе.

- [x] Тест: `crates/mw-legacy/src/convert/access.rs`, `users_manage_never_goes_to_the_no_rights_role`. Через `conversion_with_sql(V32, …)` удалить группу 1 и сослать пользователей 1 и 3 на несуществующую группу. Роль «Без прав» пуста, «Пётр» остаётся в ней. У «Ирина» отдельная роль ровно с `users_manage` и `audit_view`, больше ни у кого из пользователей `users_manage` нет. Предупреждение `users_manage_granted` одно и называет новую роль. Сейчас право получает «Без прав».
- [x] Тест: там же `every_group_flag_gives_exactly_its_permissions`. Для каждого флага — отдельная группа только с ним, ожидаемые коды записаны в тесте явно: `addZapis` — `orders_create`; `saveZapis` — `orders_edit`, `cash`; `delZapis` — `orders_delete`; `editDates` — `order_dates_edit`; `graf` — `reports_view`; `stock` — `stock_view`; `stockAdd` — `stock_create`; `stockEdit` — `stock_edit`; `stockDel` — `stock_delete`; `clients` — `clients_view`, `clients_edit`; `clientAdd` — `clients_create`; `clientDel` — `clients_delete`; `clientConcat` — `clients_merge`; `settings` — `settings_manage`, `users_manage`, `audit_view`, `data_export`; `sms` и `dates` — пусто. Пользователей перед проверкой удалить, чтобы не сработала выдача права. Тест проходит и сейчас.
- [x] Исправление и текст в `ru.ts`.
- [x] Проверки: `cargo test -p mw-legacy --lib access`, `cargo test -p mw-legacy --test import`, из `apps/ui` — `npx vitest run src/lib/import/ReportView.test.ts`.
- [x] Коммит: `Не добавлять права роли «Без прав» при переносе из MyWork 2`

**Готово, когда** после переноса роль «Без прав» всегда пуста, а управлять пользователями может хотя бы один человек.

### 3.9. Срок и список сеансов

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** нужен уже открытый сеанс, например на потерянном телефоне · **Находки:** x-sec-web-02

**Где:** `docs/mobile.md:92` («Вход на телефоне», пункт 4), `docs/mobile.md:179` («Проверка на телефоне мастерской»); для понимания — `crates/mw-core/src/auth/sessions.rs:25-28, 277-315` (`SESSION_IDLE_DAYS`, `authenticate`), `crates/mw-core/src/auth/users.rs:292-299` (`delete_user_sessions`).

**Что не так.** Сеанс закрывается после 30 дней без обращений, и каждое обращение продлевает срок. Списка сеансов в программе нет. Руководство говорит, что сеанс телефона завершают только на самом телефоне, и не подсказывает, что делать при потере. Способ есть: смена пароля или отключение учётной записи закрывает все сеансы сотрудника.

**Решение.** В этой задаче — только руководство. Предельный срок и список сеансов — новая функция с миграцией, маршрутами и экраном. По `AGENTS.md` её сначала согласуют через `superpowers:brainstorming`.

- В `docs/mobile.md` после раздела «Вход на телефоне» добавить `### Если телефон потерян`. Администратор открывает «Настройки → Пользователи» и меняет пароль сотрудника или отключает учётную запись. Сотрудник может сменить пароль сам. Закроются все его сеансы, в том числе на компьютерах, после смены пароля нужно войти заново. Без этих действий сеанс закроется сам через 30 дней без обращений.
- В пункте 4 раздела «Вход на телефоне» и в проверке на телефоне мастерской дать ссылку на новый раздел.

**Решение владельца:** нужны ли предельный срок для входа по QR-коду и список сеансов с закрытием одного из них? По умолчанию: сейчас только руководство, функция остаётся кандидатом на отдельную спецификацию. Для обсуждения: 90 дней для сеансов по QR-коду, свой список у каждого сотрудника, чужие сеансы — с правом `users_manage`.

- [x] Правка `docs/mobile.md`. Названия пунктов сверить с `apps/ui/src/lib/i18n/ru.ts`.
- [x] Проверки: ссылки и якоря в `docs/mobile.md`. Сборку и тесты не запускать.
- [x] Вопрос владельцу записан в журнал этапа.
- [x] Коммит: `Описать, как закрыть сеансы при потере телефона [skip ci]`

**Готово, когда** руководство называет действие, которое закрывает доступ с потерянного телефона без самого телефона.

### 3.10. Ключ подписи и права заданий в GitHub Actions

**Важность:** средняя · **Зависит от:** — · **Вход в программу:** не относится, речь о сборке выпусков · **Находки:** x-sec-desktop-ci-01, x-sec-desktop-ci-02

**Где:** `.github/workflows/desktop-release.yml:55-174` (задание `bundle`), `.github/workflows/ci.yml:1-16, 80, 120, 135, 196, 242`, `apps/desktop/scripts/update-release.mjs:33-41, 113-136, 285-315` (`releaseConfig`, `stagePackages`, `main`), `apps/desktop/scripts/release-workflows.test.mjs`, `docs/update-release.md:27`. Образец — `.github/workflows/sign-release.yml:46-64`.

**Что не так.**

- Ключ подписи обновлений Windows и Linux передаётся в то же задание, где выполняются скрипты зависимостей npm и Cargo. Обновление Mac уже подписывается отдельным заданием без сборки.
- `ci.yml` не ограничивает права токена на уровне файла, а два сторонних действия подключены по изменяемому тегу `v2`.

**Решение.**

1. `ci.yml`: на верхнем уровне `permissions: contents: read`, у задания `tested` остаются свои права. `Swatinem/rust-cache` (4 места) и `taiki-e/install-action` закрепить полным SHA с комментарием версии. SHA взять через `gh api repos/<владелец>/<действие>/commits/<тег версии> --jq .sha`. Действия `actions/*` оставить на тегах.
2. Задание `bundle` становится только сборкой: имя `Сборка · ${{ matrix.platform }}`, окружение `desktop-unsigned` в обоих режимах, ни одного `secrets.`. `tauri bundle` и `stage` выполняются в нём без ключа. `releaseConfig` возвращает `createUpdaterArtifacts: false`, как в `build-macos.sh`; открытый ключ остаётся в `plugins.updater.pubkey`. Встроенному обновлению это не мешает: в Tauri CLI 2.12.6 тип пакета записывает в программу `patch_binary` для каждого пакета, независимо от `createUpdaterArtifacts`, а сами пакеты NSIS, DEB и AppImage от этой настройки не меняются (сверено с `tauri-bundler/src/bundle.rs`).
3. Режим `stage` больше не подписывает: `stagePackages({ bundle, output, platform, version })` копирует и нумерует пакеты и возвращает `{ имя: sha256 }`. `main` пишет этот JSON в `GITHUB_OUTPUT` под ключом платформы, `bundle.outputs` объявляет оба ключа. Артефакт черновика — `mywork-unsigned-<платформа>`, хранить 7 дней.
4. Новое задание `sign`: `needs: [notes, bundle]`, те же условия репозитория, ветки и режима `draft`, `ubuntu-24.04`, окружение `desktop-updates`, матрица из двух платформ, **имя `${{ matrix.platform }}`**. Шаги: checkout с `fetch-depth: 0` и `persist-credentials: false`, Node 24, `npm ci --ignore-scripts` только в `apps/desktop`, загрузка артефакта в `${{ runner.temp }}/mywork-<платформа>`, шаг «Сверить и подписать пронумерованные пакеты», выгрузка этой же папки как `mywork-<платформа>`. В шаге подписи — `node apps/desktop/scripts/update-release.mjs sign`, прежняя проверка обоих секретов на пустоту, `RELEASE_TAG`, `RELEASE_PLATFORM`, `MW_UPDATER_PUBLIC_KEY`, два секрета и `PACKAGE_SUMS: ${{ needs.bundle.outputs[matrix.platform] }}`, без `GH_TOKEN`.
5. Новый режим `sign` в `update-release.mjs` и `signPackages({ folder, platform, version, publicKey, sums, env })`: состав файлов точно совпадает с `sums`, SHA-256 сверяется до и после подписи, затем `checkedSignature`.

Имена заданий `windows-x64`, `linux-x64` и слово «подписать» в названии шага проверяет `verifyBuild` в `apps/desktop/scripts/release-inputs.mjs:49-52`. Список `expected` там не дополнять: при успешном запуске и так проверяются все задания, а от его длины зависит разбор выпуска 0.1.9. Имена и состав итоговых артефактов не меняются, поэтому `mac-release.mjs` и `sign-release.yml` остаются прежними.

**Не менять:** матрицы ОС (только Windows и Linux, сборка Mac остаётся локальной), режим `manual` без подписи, порядок выпуска Mac. Задачу не начинать между запуском `draft` и публикацией этого выпуска. `desktop-release.yml` ради проверки не запускать.

- [x] Тест: `apps/desktop/scripts/release-workflows.test.mjs`, «каждый workflow ограничивает токен и закрепляет сторонние действия»: у каждого файла есть `permissions` верхнего уровня, каждое `uses:` вне `actions/` и `./` закреплено 40 шестнадцатеричными цифрами. Сейчас падает на `ci.yml`.
- [x] Исправление `ci.yml`. В `docs/development/testing.md`, раздел «Зависимости и лицензии», одной строкой указать, как обновлять закреплённые SHA.
- [x] Коммит: `Закрепить версии сторонних действий CI и права заданий`
- [x] Тест: там же «ключ обновлений доступен только заданиям подписи». В задании `bundle` нет `secrets.`, окружение не `desktop-updates`. В каждом задании с `TAURI_SIGNING_PRIVATE_KEY` нет `cargo`, `tauri build`, `tauri bundle`, `npm run build` и `npm ci` без `--ignore-scripts`, а в шаге с ключом нет `GH_TOKEN`. Сейчас падает на `bundle`.
- [x] Тесты: `apps/desktop/scripts/update-release.test.mjs`. Ожидание `createUpdaterArtifacts` — `false`. Подготовка фикстуры вызывает `stagePackages`, затем `signPackages`. Случай «отказывается от подписи при изменении пакета, описи или состава файлов» проверяет отказ `signPackages` при несовпадении суммы и при лишнем файле.
- [x] Исправление: `update-release.mjs`, затем `desktop-release.yml`.
- [x] `docs/update-release.md:18`: `desktop-unsigned` используют все сборки Windows и Linux, в том числе для черновика. `docs/update-release.md:27`: закрытый ключ получают только задания подписи на Linux, которые не собирают программу и не выполняют скрипты зависимостей.
- [x] Проверки: из `apps/desktop` — `npm ci --ignore-scripts`, `node --test scripts/*.test.mjs`.
- [ ] После push — обычный CI на Windows и Linux.
- [x] Коммит: `Подписывать пакеты Windows и Linux в отдельном задании`

**Готово, когда** тесты подтверждают, что ключ подписи не попадает в задания со сборкой, а состав файлов выпуска прежний. Настоящая подпись проверяется при ближайшем `draft`; до этого в журнале отметить её как непроверенную.

## Завершение этапа

- [x] Проверки этапа целиком: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` на SQLite и PostgreSQL по `docs/development/testing.md#полный-набор`; `cargo clippy --all-targets -- -D warnings` и `cargo test` из `apps/desktop/src-tauri`; `npm run verify` из `apps/ui`; `node --test scripts/*.test.mjs` из `apps/desktop`.
- [x] Сквозные сценарии входа, клиентов и вложений в Chromium и WebKit на свежих сборках.
- [x] Итог этапа записан в журнал: что проверено, что осталось непроверенным (подпись на GitHub до ближайшего `draft`, расход памяти на реальном VPS), ответы владельца по 3.7 и 3.9, напоминание проверить роль «Без прав» в уже перенесённой базе.
