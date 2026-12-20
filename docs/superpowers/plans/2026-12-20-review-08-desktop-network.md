# Этап 8. Настольная программа и сеть

> Рабочие места реже теряют связь с мастерской и быстрее работают с VPS, большие файлы доходят по медленному каналу, а программа не зависает при закрытии и показывает, что делает при долгом запуске. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- `apps/desktop/src-tauri` — отдельное рабочее пространство Cargo. Команды `cargo` для него выполняйте из этой папки, для `crates/` — из корня.
- Модульные тесты на Mac проверяют общую логику. Строка «На Mac / вне Mac» в задаче называет то, что подтвердит только CI на Windows и Linux или ручная проверка. Такие пункты записывайте в журнал как непроверенные, задачу они не задерживают.
- Принцип долгих передач один для всех: срок ограничивает простой без новых данных, а не всю передачу. Значения сведены в задаче 8.5, задача 8.3 вводит первую часть.
- Тестам сети нужны короткие сроки. Передавайте срок параметром, рабочее значение оставляйте в константе.

### 8.1. Поиск мастерской в сети на Windows

**Важность:** средняя · **Зависит от:** — · **Находки:** desktop-network-01

**Где:** `apps/desktop/src-tauri/src/network/discovery.rs:53-61` (`respond`), `:67-92` (`discover`); `apps/desktop/src-tauri/src/network/host.rs:286-294` (`Serving::start`, только для понимания).

**Что не так.** Любая ошибка `recv_from` навсегда завершает цикл ответов хоста. На Windows ошибку даёт датаграмма длиннее буфера (128 байт) и ответ «порт недоступен» на прошлую отправку. После одной такой датаграммы «Найти мастерскую» на других компьютерах ничего не находит, а хост показывает, что его можно найти. Помогает только перезапуск хоста. В `discover` та же ошибка обрывает поиск раньше 1,5 секунды.

**Решение.** Новая функция `pub(super) async fn receive(socket: &UdpSocket, buffer: &mut [u8]) -> (usize, SocketAddr)`. При ошибке она ждёт 100 мс и повторяет приём. В журнал через `tracing::warn!` идёт только первая ошибка подряд, иначе сломанный сокет даст десять строк в секунду. `respond` вызывает её в бесконечном цикле: остановку хоста уже обеспечивает `select!` в `Serving::start`. `discover` вызывает её внутри `timeout_at(deadline, …)` и заканчивает только по сроку или при 64 найденных.

**На Mac / вне Mac.** На macOS лишняя часть датаграммы отбрасывается без ошибки, поэтому ошибку приёма на Mac создаёт второй тест. Случай с длинной датаграммой по-настоящему проверит задание `desktop` в CI на Windows.

- [x] Тест: `apps/desktop/src-tauri/src/network/tests.rs`, `discovery_keeps_listening_after_an_oversized_datagram` — на 127.0.0.1 отправить 1024 байта, затем `QUERY`; повторные вызовы `receive` с буфером 128 байт под общим сроком 3 с доходят до датаграммы, равной `QUERY`.
- [x] Тест там же: `discovery_keeps_listening_after_a_receive_error` — сокет через `connect` привязан к только что освобождённому порту и отправляет байт, чтобы получить `ConnectionRefused`. Затем порт занят снова, с него приходит `QUERY`. `receive` возвращает `QUERY` за 3 с.
- [x] Исправление.
- [x] Проверки из `apps/desktop/src-tauri`: `cargo test discovery`, `cargo clippy --all-targets -- -D warnings`.
- [x] Коммит: `Продолжать поиск мастерской в сети после ошибки приёма`

**Готово, когда** после ошибочной датаграммы хост отвечает на следующий запрос поиска без перезапуска.

### 8.2. Сертификат хоста и обрыв TLS

**Важность:** средняя · **Зависит от:** — · **Находки:** desktop-network-02, desktop-network-07, f-modes-network-10

**Где:** `apps/desktop/src-tauri/src/network/tls.rs:40-89` (`identity`), `:159-165` (`FailedStep`), `:207-237` (`open_tls`), `:361-411` (`connect_root`, `check_root`); `apps/desktop/src-tauri/src/network/relay.rs:303-320` (`Peer::check_public`); `apps/desktop/src-tauri/src/network/mod.rs:31-37` (`CHANGED`, `identity_error`); `apps/ui/src/lib/settings/vps/errors.ts:158-165`. Образец записи: `apps/desktop/src-tauri/src/network/phone_tls.rs:116-125`.

**Что не так.**
- Обрыв рукопожатия TLS с VPS выдаётся за смену сертификата. Прокси перезапустился, а сотрудник читает «Сертификат мастерской изменился. Подключение заблокировано». При подключении места `select_workshop` ещё и забывает проверенный адрес, а у владельца восстановление останавливается с `wrong_server` до попытки войти по SSH. Истёкший сертификат с тем же корнем тоже назван сменой.
- `workshop-tls.json` пишется сразу под окончательным именем. Если при первом включении хоста пропало питание, остаётся неполный файл. Дальше хост не включается, а ошибка не называет файл.

**Решение.**
- `FailedStep::Tls` заменить тремя случаями: `Rejected`, `Expired`, `Interrupted`. В `open_tls` причину брать из `e.get_ref().and_then(|e| e.downcast_ref::<Error>())`: `InvalidCertificate` с `CertificateError::Expired`, `ExpiredContext`, `NotValidYet` или `NotValidYetContext` — `Expired`, другой `InvalidCertificate` — `Rejected`, всё остальное — `Interrupted`. Отказы в начале `check_root` (отпечаток корня, `store.add`) — `Rejected`.
- `connect_root`: `Rejected` → `CHANGED`; `Interrupted` → «Проверьте соединение с мастерской»; `Expired` → новая константа `EXPIRED` в `network/mod.rs` с текстом «Сертификат мастерской не действует на дату этого компьютера. Проверьте дату и сообщите администратору.». `EXPIRED` в `identity_error` не добавлять: тогда повтор соединения и восстановление через SSH продолжатся.
- `check_public`: для `tls` коды `verify` (`Rejected`), `expired`, `interrupted`. В `errors.ts` в ветке `stage === 'tls'` добавить тексты: `expired` — «сертификат не действует на дату этого компьютера.», `interrupted` — «связь прервалась при проверке сертификата. Повторите проверку.».
- `identity`: запись через `tempfile::NamedTempFile::new_in(dir)`, `write_all`, `sync_all`, `persist_noclobber`. Ошибка чтения или разбора: «Не удалось прочитать сертификат мастерской из файла workshop-tls.json. Восстановите файл из копии папки данных.». Повреждённый файл не пересоздавать: рабочие места закрепили прежний отпечаток.

**Не менять:** `connect` и `handshake` для хоста в локальной сети, там смена определяется по предъявленному отпечатку.

- [x] Тест: `network/tests.rs`, `vps_handshake_interruption_is_not_a_certificate_change` — корень из `Authority::generate`, слушатель принимает TCP и закрывает соединение: `identity_error` для ошибки `connect_root` равна `false`. Лист от другого корня даёт `CHANGED`. Корень и лист, выпущенные с `now` на 400 дней раньше, дают `EXPIRED`. До исправления первый и третий случаи возвращают `CHANGED`.
- [x] Тест там же: `host_certificate_is_created_once_without_leftovers` — после `tls::identity` в папке только `workshop-tls.json`, на Unix права 0600, второй вызов возвращает тот же `pin` и не меняет байты. Пустой файл даёт ошибку с именем файла и остаётся пустым.
- [x] Тест: `apps/ui/src/lib/settings/vps/errors.test.ts` (новый) — коды `expired` и `interrupted` дают разные тексты, прежний текст `verify` сохранён.
- [x] Исправление разбора ошибок TLS и текстов.
- [x] Исправление записи `workshop-tls.json`.
- [x] Проверки: из `apps/desktop/src-tauri` — `cargo test network::tests`, `cargo test vps::`; из `apps/ui` — `npx vitest run src/lib/settings/vps`, `npm run check`.
- [x] Коммит: `Отличать обрыв TLS от смены сертификата и записывать ключ хоста целиком`

**Готово, когда** о смене сертификата программа сообщает только при отказе его проверки, а прерванное создание ключа не оставляет файла под рабочим именем.

### 8.3. Реле не ждёт бесконечно

**Важность:** средняя · **Зависит от:** — · **Находки:** desktop-network-03, desktop-network-05

**Где:** `apps/desktop/src-tauri/src/network/relay.rs:18-19` (`HOST_SILENCE`), `:203-232` (`send_stream`), `:449-469` (`serve`); `apps/desktop/src-tauri/src/launch.rs:61-73` (`Running::shutdown`), `:98-101`. Образец срока остановки: `crates/mw-server/src/server.rs:276-305`.

**Что не так.**
- Реле рабочего места при остановке ждёт все открытые запросы без срока. Пользователь выгружает большой файл и нажимает ⌘Q: окно скрыто, процесс держит замок папки данных, новая копия программы не запускается.
- Срок ответа хоста действует только до заголовков. Если компьютер мастерской потерял питание посреди файла, скачивание ждёт без конца и без ошибки.

**Решение.**
- `serve(listener, ui_dir, peer, stop, grace: Duration)`. После сигнала `stop` запускается срок, по истечении ожидание прекращается с `tracing::warn!` и `Ok(())` — тот же приём с `select!`, что в `Server::serve`. В `launch::start` передать `mw_api::REQUEST_TIMEOUT`. Уже принятые соединения оборвёт выход процесса, как у встроенного сервера.
- Тип `HostBody` в `relay.rs`, который реализует `hyper::body::Body` поверх тела ответа, и функция `fn limit_silence(body: Body, silence: Duration) -> Body`. Отсчёт начинается, когда кадр запрошен и ещё не получен, и сбрасывается с каждым кадром. Поэтому медленное чтение самим окном простоем не считается. По истечении срока тело завершается ошибкой, причина пишется через `crate::support::network`. `size_hint` и `is_end_stream` передавать от внутреннего тела.
- В `send_stream` оборачивать все ответы, кроме 101, со сроком `HOST_SILENCE` (75 с). Общего срока передачи нет.

- [x] Тест: `network/tests.rs`, `relay_shutdown_does_not_wait_for_a_silent_host` — `serve` со сроком 300 мс перед TLS-хостом, который принял `POST /api/v1/orders/1/files` и молчит. После `stop.send(())` задача завершается за 3 с. До исправления не завершается.
- [x] Тест там же: `response_body_fails_when_the_host_falls_silent` — тело отдаёт один блок и замолкает, срок 250 мс: первый блок прочитан, следующее чтение — ошибка за 3 с. Тело из пяти блоков с паузами 100 мс читается полностью.
- [x] Исправление остановки; два существующих вызова `relay::serve` в тестах получают новый параметр.
- [x] Исправление тела ответа.
- [x] Проверки из `apps/desktop/src-tauri`: `cargo test network::`, `cargo test launch::`, `cargo clippy --all-targets -- -D warnings`.
- [x] Коммит: `Ограничить остановку реле и ожидание замолчавшего хоста`

**Готово, когда** закрытие рабочего места занимает не больше 30 секунд, а скачивание с отключившегося хоста завершается ошибкой через 75 секунд тишины.

### 8.4. Подготовка переноса не мешает закрыть программу

**Важность:** средняя · **Зависит от:** 5.2 · **Находки:** desktop-network-04

**Где:** `apps/desktop/src-tauri/src/network/mod.rs:269-274` (`change_mode`), `:351-355` (`stop`), `:969-1001` (`prepare_transfer`); `crates/mw-core/src/attachments/transfer.rs:68-102` (`copy_verified`); `crates/mw-core/src/attachments/tree.rs:99-105` (`check_cancel`), `:171-236` (`file_digest`, `tree_digest`, `package_digest`, `digest`); `crates/mw-core/src/transfer.rs:39-49` (`checksums`), `:174-207` (`export_workshop`); `crates/mw-core/src/backups/copy.rs:41-56` (`Checksums::read`).

**Что не так.** `prepare_transfer` держит блокировку `state` всё время копирования базы и вложений. Через неё проходит `Network::stop`, а сигнал отмены копированию даёт только остановка сервера, которая идёт после. При десятках гигабайт фото закрытая программа работает скрыто до конца копирования и не даёт запустить себя снова. Раздел «Сеть» всё это время не отвечает. Подсчёт контрольных сумм сигнал отмены не проверяет совсем.

**Решение.**
- В `prepare_transfer` первым взять `let _mode = self.change_mode()?`, под `state` проверить режим и сразу отпустить `state`. `_mode` и `_access` держать до конца выгрузки: сменить режим или заменить базу в это время нельзя.
- Текст отказа `change_mode`: «Дождитесь окончания обновления, смены режима сети или подготовки переноса». Его увидит и тот, кто откроет папку заказа во время подготовки.
- Порядок в `Running::shutdown` не менять: когда `state` свободна, сервер сам отменяет копирование.
- В `tree.rs` добавить `file_digest_until(path, cancel: &CancellationToken)` с `check_cancel` перед каждым блоком. `digest` и `tree_digest` получают параметр `cancel`. `file_digest(path)` и `package_digest(root)` сохраняют сигнатуру и передают новый токен. `Checksums::read` и `transfer::checksums` принимают `cancel`. В `copy_verified` и `export_workshop` передать `shutdown_token()`, остальные вызовы получают `CancellationToken::new()`.

**Не менять:** `select_workshop`, который держит `state` на время коротких сетевых проверок; состав копии и правила обхода в `tree.rs` (их правит этап 5).

- [x] Тест: `network/tests.rs`, `preparing_a_transfer_does_not_block_shutdown`, через `all_backends()`, подготовка как в `only_signed_in_local_admin_can_prepare_the_transfer`. `prepare_transfer` закрепить через `Box::pin` и один раз опросить `futures_util::poll!` — ещё выполняется. Не опрашивая его, `timeout(2 с, net.stop())` завершается, `net.change_mode()` возвращает ошибку. Затем подготовка доходит до успеха. До исправления `stop` не завершается.
- [x] Тест: `crates/mw-core/src/attachments/tree.rs`, `a_cancelled_digest_stops` — при отменённом токене `tree_digest` и `file_digest_until` возвращают `ErrorKind::Interrupted`, при обычном сумма та же, что у `file_digest`.
- [x] Исправление блокировки.
- [x] Исправление отмены подсчёта сумм.
- [x] Проверки: из корня — `cargo test -p mw-core attachments::tree`, `cargo test -p mw-core --test transfer`, `cargo test -p mw-core --test backups`; из `apps/desktop/src-tauri` — `cargo test network::tests`.
- [x] Коммит: `Освобождать состояние сети на время подготовки переноса и отменять её при закрытии`

**Готово, когда** во время подготовки раздел «Сеть» отвечает сразу, а закрытие программы прерывает и копирование, и подсчёт сумм.

### 8.5. Медленный канал: загрузки, файлы и обновления

**Важность:** средняя · **Зависит от:** 3.5, 8.3 · **Находки:** api-core-01, desktop-main-03, desktop-print-updates-03

**Где:** `crates/mw-api/src/middleware.rs:102-171` (`request_timeout`, `time_limit`, `with_timeout`), `:218-243` (`is_upload_route`); `crates/mw-api/src/lib.rs:278`; `crates/mw-api/src/routes/folders.rs:77-79` (`upload`); `apps/desktop/src-tauri/src/network/relay.rs:197-218`; `apps/desktop/src-tauri/src/order_file.rs:131-194` (`download`); `apps/desktop/src-tauri/src/updates/github.rs:69-107` (`get`, `json`), `:226-240`; `apps/desktop/src-tauri/src/vps/release.rs:98-103`.

**Что не так.** Срок отсчитывается на всю передачу, поэтому рабочая, но медленная загрузка обрывается, и повтор обрывается так же.
- Сервер: 30 секунд на приём тела вместе с записью. PDF на 10 МБ по каналу 2 Мбит/с, фото с телефона и прайс получают 503.
- Файл заказа для внешней программы: 90 секунд. Для разрешённых 100 МБ нужно 9 Мбит/с.
- Обновление и пакет VPS: 15 минут. На 0,8 Мбит/с пакет 100 МБ не докачивается никогда, а программа сообщает об отсутствии связи.

**Решение.** Срок считает простой: каждый новый блок начинает отсчёт заново.

| Где | Сколько ждём новый блок |
| --- | --- |
| Сервер, тело загрузки | `TRANSFER_SILENCE` = 60 с, как сейчас у рабочих файлов и по умолчанию у nginx |
| Реле, тело ответа хоста | `HOST_SILENCE` = 75 с (8.3) |
| Реле, отправка загрузки | `UPLOAD_SILENCE` = `TRANSFER_SILENCE + REQUEST_TIMEOUT + 5 с` = 95 с: реле считает блок отправленным, когда он ещё в буфере системы, поэтому даёт запас на его доставку и ответ сервера |
| Файл заказа | `FILE_SILENCE` = 90 с, чтобы раньше сработал срок реле (75 с) с записью причины |
| Обновление и пакет VPS | 40 с, уже задано в `github::client()`. Скачиваются с GitHub напрямую, со сроками сервера и реле не связаны |

- Новый модуль `crates/mw-api/src/transfer.rs`: `pub const TRANSFER_SILENCE: Duration`; `pub struct Progress` (время последнего блока, `Clone`); `pub fn track(body: Body) -> (Body, Progress)` — тело обновляет отметку на каждом кадре и передаёт `size_hint` и `is_end_stream`; `pub async fn until_silent<F: Future>(progress: &Progress, silence: Duration, work: F) -> Option<F::Output>` — `None`, если с начала или последнего блока прошло `silence`.
- Проверку пути из `is_upload_route` вынести в `fn upload_route(method: &Method, path: &str) -> bool`. Рядом `pub fn buffered_upload(method, path) -> bool`: все маршруты загрузки, кроме `POST /orders/{id}/files`.
- `with_timeout` получает ещё один параметр `silence: Duration`, остальные параметры и исключения не менять. Для `buffered_upload` обернуть тело через `track` и ждать `until_silent`, остальным — прежний `time_limit`. При простое ответ и запись в журнал те же, что при тайм-ауте, текст причины «Передача данных остановилась · лимит … мс». После последнего блока у обработчика те же 60 с на запись.
- У `POST /orders/{id}/files` остаётся 24 ч: паузу он ограничивает сам, а сброс большого файла на диск может идти дольше минуты. В `folders.rs` число 60 заменить на `TRANSFER_SILENCE`.
- В `relay.rs` — `enum Deadline { Total(Duration), Silence(Duration) }` и `fn deadline(method: &Method, path: &str) -> Deadline`: для `buffered_upload` — `Silence(UPLOAD_SILENCE)`, иначе `Total(request_timeout + 5 с)`. `send_stream` ждёт ответ по нему, для `Silence` через `track` и `until_silent`.
- `order_file::download` получает параметр `silence: Duration`. Вместо `.timeout(90 с)` — `.connect_timeout(10 с)` и `.read_timeout(silence)`, рабочее значение — `FILE_SILENCE`. `read_timeout` действует и до заголовков. Для ошибки с `is_timeout()` и обрыва тела — новый текст «Связь прервалась, файл не загружен. Повторите попытку или скачайте файл стрелкой справа.».
- `github::get`: параметр `timeout: Option<Duration>`. `json` передаёт `Some(30 с)`, `Package::download` — `None`. В `vps/release.rs` убрать `.timeout(900 с)`. Докачку с места обрыва не делать.

**Не менять:** пределы размеров, `DOWNLOADING` и два одновременных приёма фото с телефонов в `crates/mw-core/src/mobile.rs`. Медленный телефон займёт место дольше, остальные получат прежнюю просьбу повторить.

- [x] Тест: `middleware.rs`, `uploads_are_limited_by_silence_not_by_total_time` — обычный срок 20 мс, простой 200 мс, обработчик читает тело целиком. Шесть блоков с паузой 60 мс дают 200 для `POST` `/api/v1/orders/3/attachments`, `/clients/3/attachments`, `/intake-drafts/k/attachments`, `/stock/3/photos`, `/mobile/photos`, `/stock/load/read` и `PUT /settings/logo`. Замолчавшее тело — 503 `timeout`. `POST /api/v1/orders/3/attachments/x` с теми же блоками — 503. До исправления загрузки получают 503.
- [x] Тест: модуль тестов в `relay.rs`, `relay_waits_for_uploads_by_silence` — `deadline` для `POST /api/v1/orders/3/attachments` — `Silence(95 с)`, для `POST /api/v1/orders/3/files` — `Total(24 ч + 5 с)`, для `GET /api/v1/orders/3` — `Total(35 с)`. Там же `TRANSFER_SILENCE < UPLOAD_SILENCE` и `HOST_SILENCE < FILE_SILENCE`.
- [x] Тест: `order_file.rs`, `a_slow_but_live_download_finishes_and_a_silent_one_fails` — шесть частей с паузой 100 мс при сроке 300 мс приняты; первая часть и тишина дают ошибку с новым текстом.
- [x] Тест: `updates/tests.rs`, `slow_package_download_is_limited_only_by_stalls` — `get` сделать `pub(super)`, клиент обычный с `read_timeout` 200 мс, сервер отдаёт тело по 50 мс в течение 500 мс: с `None` все байты, с `Some(200 мс)` ошибка, при тишине ошибка и с `None`.
- [x] Исправление сервера и реле.
- [x] Исправление файла заказа и обновлений.
- [x] Проверки: из корня — `cargo test -p mw-api --lib middleware`, `cargo test -p mw-api --test attachments`, `cargo test -p mw-api --test mobile`, `cargo test -p mw-api --test stock_load`; из `apps/desktop/src-tauri` — `cargo test network::tests`, `cargo test order_file`, `cargo test updates::`.
- [x] Коммит: `Ограничивать простой передачи, а не её полное время`

**Готово, когда** загрузка, файл заказа и обновление доходят при любой скорости, пока данные идут, и завершаются ошибкой, когда поток остановился.

### 8.6. Соединения, кэш и сжатие на рабочем месте

**Важность:** средняя · **Зависит от:** 8.3, 8.5 · **Находки:** desktop-network-06, desktop-network-08, x-performance-02

**Где:** `apps/desktop/src-tauri/src/network/relay.rs:39-98` (`request_headers`, `response_headers`), `:132-233` (`send`, `send_stream`), `:391-469` (`forward`, `serve`); `apps/desktop/src-tauri/src/network/host.rs:300`, `:336-345` (пределы хоста); `crates/mw-api/src/routes/attachments.rs:293-301` (`serve`); `crates/mw-api/src/lib.rs:253-292` (`router`); `Cargo.toml:46`.

**Что не так.** Рабочее место с VPS медленнее, чем позволяет канал.
- На каждый запрос открываются новые TCP и TLS. При задержке 60 мс это около 180 мс ожидания вместо 60.
- Реле убирает `Cache-Control` у неизменяемых фото. После перезапуска программы те же миниатюры и оригиналы скачиваются заново.
- Ответы не сжимаются, хотя страница из 100 заказов — сотни килобайт. Реле к тому же не пропускает заголовки сжатия.

**Решение: соединения.** В `relay.rs` — `struct Pool` (`Clone`, внутри `Arc<Mutex<Vec<Idle>>>`, где `Idle` — `SendRequest<Body>` и время возврата). Его создаёт `serve` и передаёт в `forward`.
- Не больше 6 свободных соединений, срок 5 с: хост закрывает простаивающее через 10 с. Брать последнее возвращённое. Перед использованием дождаться `ready()` не дольше 100 мс, иначе закрыть.
- Соединение возвращает `HostBody` (8.3), когда тело прочитано до конца. Для пустого тела (`is_end_stream()` сразу) — при получении ответа. Брошенное или оборванное тело закрывает соединение.
- Отправка через `try_send_request` (hyper 1.12). Если ошибка вернула запрос через `take_message()`, он не ушёл: отправить по новому соединению при любом методе. Если не вернула, повторить один раз только GET и HEAD. Запись второй раз не отправлять.
- WebSocket, `check_public`, `verify` и `send` без набора по-прежнему открывают своё соединение. Сертификат проверяется при открытии каждого канала, возобновление сеансов TLS не включать.

**Решение: кэш.** Строку вынести в `pub const IMMUTABLE_ATTACHMENT_CACHE` в `mw-api`, её используют маршрут и реле. `response_headers` переносит `Cache-Control` только при точном совпадении с ней и только для `image/*` из списка разрешённых. У остальных ответов остаётся `no-store`.

**Решение владельца:** можно ли хранить фото заказов в кэше окна на диске рабочего места? Кэш отдельный для каждой мастерской, но общий для сотрудников, которые входят на этом компьютере по очереди. По умолчанию: да. Так уже работают браузер и компьютер с базой, а адрес фото программа узнаёт только из ответов с проверкой прав. Чтобы запретить, достаточно не переносить заголовок и записать причину в комментарии к `response_headers`.

**Решение: сжатие.**
- `tower-http`: добавить `compression-gzip`. В `router` самым внешним слоем — `CompressionLayer` с условием: больше 1 КиБ и тип `application/json`, `text/html`, `text/css`, `text/javascript`, `application/javascript` или `image/svg+xml`. Слой ставить, только если `!config.loopback()`: для своего окна сжатие лишь тратит процессор.
- Сжимать только ответы на GET: слой перед сжатием убирает `Accept-Encoding` у других методов. Токены входа и билеты выдаются через POST и не сжимаются.
- Реле передаёт хосту `Accept-Encoding: gzip`, если окно его поддерживает. Исключения — `/api/v1/server-info`, чьё тело реле читает само, и WebSocket. Обратно пропускает `Content-Encoding` только со значением `gzip`.
- `deploy/vps/proxy.conf` не менять.

- [x] Тест: `network/tests.rs`, `relay_reuses_the_connection_for_sequential_requests` — три GET через `serve` с полным чтением тела: хост принял одно соединение TCP (сейчас три). Хост закрыл свободное соединение: следующий GET проходит, POST приходит на хост ровно один раз.
- [x] Тест там же: `relay_keeps_only_the_immutable_image_cache_header` — `image/jpeg` с точной строкой сохраняет заголовок; `application/json` с ней же и `image/jpeg` с `public, max-age=…` — нет.
- [x] Тест там же: `relay_passes_only_gzip` — `content-encoding: gzip` сохраняется, `br` отбрасывается; запрос `/server-info` уходит без `Accept-Encoding`.
- [x] Тест: `crates/mw-api/tests/orders.rs`, `json_lists_are_gzipped_on_request`, через `all_backends()` — сетевой адрес, список больше 1 КиБ, `Accept-Encoding: gzip`: ответ сжат, после распаковки (`flate2` в `dev-dependencies`) JSON тот же. Без заголовка, на loopback, у JPEG и у ответа на вход `Content-Encoding` нет.
- [x] Исправление соединений. Коммит: `Повторно использовать соединения рабочего места с мастерской`
- [x] Исправление кэша. Коммит: `Хранить неизменяемые фото в кэше рабочего места`
- [x] Исправление сжатия, `Cargo.lock` в корне и в `apps/desktop/src-tauri` с одинаковыми версиями новых крейтов. Коммит: `Сжимать списки и страницы при работе по сети`
- [x] Проверки: из корня — `cargo test -p mw-api --test orders`, `--test attachments`, `--test static_ui`, `--test order_events`, `cargo deny check licenses`; из `apps/desktop/src-tauri` — `cargo test network::`; из `apps/desktop` — `npm run licenses`.

**На Mac / вне Mac.** Набор соединений и заголовки проверяют тесты на Mac. Что WebView2 в Windows и WebKitGTK в Linux берут фото из кэша после перезапуска, видно только вручную по журналу запросов хоста.

**Готово, когда** последовательные запросы идут по одному соединению, фото после перезапуска места не скачиваются повторно, а список заказов по сети приходит сжатым.

### 8.7. Восстановление доступа администратора на хосте

**Важность:** средняя · **Зависит от:** — · **Находки:** f-modes-network-08

**Где:** `apps/desktop/src-tauri/src/admin.rs:13-32` (`create_import_admin`, `check_local`), `:66`; `apps/desktop/src-tauri/src/recovery.rs:17-23` (`local_only`); `README.md:171-188`; `apps/ui/src/lib/i18n/ru.ts:1855-1856` (`recoveryLocal`).

**Что не так.** `create-admin` требует отключить режим хоста, а отключить его можно только после входа. Если на компьютере с хостом потерян единственный пароль администратора, остаётся ручная правка `network.json`, о которой нигде не сказано. Запрет не нужен: база своя, папка под замком, сетевые службы во время команды не работают.

**Решение.** В `recovery.rs` рядом с `local_only` — `pub(super) fn own_database(data: &Path) -> bool`: `Settings::read` успешен, `settings.peer` пуст, `RESTORE_MARKER` и `RESTORE_STAGING` отсутствуют. Поле `host` не проверяется. Базу, перенесённую на VPS, отсекает сама `Settings::read`. Общую проверку двух отметок вынести, чтобы не повторять. Оба вызова `check_local` перевести на `own_database`. Новый текст: «Команда доступна на компьютере с базой мастерской. Проверьте настройки сети и завершите восстановление из копии.». Условие «только после импорта из MyWork 2» сохранить.

В README заменить «только в локальном режиме» на «на компьютере с базой, в том числе с включённым режимом хоста», в подсказке входа — «Для локальной базы» на «На компьютере с базой».

**Не менять:** `local_only` и выбор копии при запуске, их закрепляет тест `recovery_is_only_offered_for_a_local_database_startup_failure`.

- [x] Тест: `admin.rs`, новый модуль тестов, `recovery_allows_host_but_not_client_or_pending_restore` — `network.json` с `{"host":8443}` и пустая папка проходят `check_local`; корректный `peer` с записью в `pins`, повреждённый `network.json` и `RESTORE_MARKER` — нет. До исправления первый случай — ошибка.
- [x] Исправление кода, README и подсказки.
- [x] Проверки: из `apps/desktop/src-tauri` — `cargo test admin`, `cargo test recovery`; из `apps/ui` — `npm run check`.
- [x] Коммит: `Разрешить восстановление администратора при включённом режиме хоста`

**Готово, когда** на закрытой программе с включённым хостом команда доходит до запроса пароля, а на рабочем месте отказывает.

### 8.8. Порты рабочего места и запуска

**Важность:** мелкая · **Зависит от:** — · **Находки:** f-modes-network-09, desktop-main-07

**Где:** `apps/desktop/src-tauri/src/network/mod.rs:174-216` (`Settings::client_listener`); `apps/desktop/src-tauri/src/launch.rs:18-23`, `:110-118` (`start`), `:137-192` (`choose_port`, `port_is_free`, `random_number`, `port_taken`); `crates/mw-server/src/server.rs:97-206`; `crates/mw-server/src/config.rs:70-78` (`ServerError`); `docs/development.md:72-80`.

**Что не так.**
- К порту окна привязаны запомненный вход, виды таблиц и черновики. Рабочее место берёт порт у ОС из временного диапазона, где его чаще занимают другие программы. После перезагрузки Windows порт занят, окно открывается на новом, и всё сохранённое пропадает из вида. Локальный режим этого намеренно избегает.
- Встроенный сервер занимает порт в самом конце запуска. Если порт перехватили, запуск повторяется целиком: база после «нештатного» завершения проверяется второй раз, а итог прерванного импорта теряется.

**Решение.**
- `choose_port`, `random_number` и `port_is_free` сделать `pub(crate)`. В `client_listener`, когда сохранённый порт не подошёл, брать `choose_port(None, random_number, свободен)`, где «свободен» исключает `local_port` и значения `self.ports`. Если порт заняли до привязки, перейти к следующей попытке из 32. Ноль — запасной путь через ОС, как сейчас. Сохранённые порты вне диапазона не менять.
- `TcpListener` занимать в начале `start_with_proxies` и `start_with_db`, после проверок папки интерфейса и часового пояса, до `apply_restore_on_start` и `health::Run::begin`. Готовый слушатель передавать в `start_with_restore`. Новый вариант `ServerError::Listen { address: SocketAddr, source: io::Error }` с прежним текстом «не удалось занять адрес …».
- В `launch::start` повторять запуск с портом 0 только при `ServerError::Listen` и `port_taken`. Отказ в доступе к папке данных больше не выдаётся за занятый порт.

Порт теперь открыт раньше готовности базы, ранние запросы ждут в очереди. Установщик VPS к этому готов: `api()` в `deploy/vps/vps.py` ждёт ответа HTTP со сроком 3 с и повторяет 30 раз.

- [x] Тест: `network/tests.rs`, дополнить `workstation_persists_its_own_origin_and_serves_the_installed_ui_offline` — новый порт в 20000–29999 и отличается от `local_port` и сохранённых; записанный ранее свободный порт вне диапазона сохраняется.
- [x] Тест: `crates/mw-server/tests/server.rs`, `a_busy_port_stops_the_start_before_the_data_folder_is_touched` — порт занят `std::net::TcpListener`: `Server::start` возвращает `ServerError::Listen`, файлов `mywork-health.json` и `mywork.db` нет. До исправления оба созданы. База здесь всегда файловая SQLite.
- [x] Исправление порта рабочего места.
- [x] Исправление привязки сервера; в `docs/development.md` дописать, что тот же диапазон у рабочего места.
- [x] Проверки: из корня — `cargo test -p mw-server --test server`; из `apps/desktop/src-tauri` — `cargo test launch::`, `cargo test network::tests`.
- [x] Коммит: `Занимать порт до работы с базой и выбирать устойчивый порт рабочего места`

**На Mac / вне Mac.** Выбор порта и порядок запуска проверяют тесты. Резервирование диапазонов самой Windows (`PermissionDenied`) можно увидеть только на Windows.

**Готово, когда** новое рабочее место получает порт 20000–29999, а занятый порт не приводит к повторной проверке базы.

### 8.9. Окно на время долгого запуска

**Важность:** средняя · **Зависит от:** 7.5, 8.8 · **Находки:** desktop-main-01

**Где:** `apps/desktop/src-tauri/src/lib.rs:60-68` (`Start`), `:92-146` (`startup_directory`, `run`), `:213-273` (`setup`, обработчик событий), `:281-370` (`open`), `:432-452` (`shut_down`); `apps/desktop/src-tauri/capabilities/default.json` (только сверить).

**Что не так.** Возврат с VPS, восстановление из копии, миграции и проверка базы после сбоя выполняются на главном потоке до появления окна. На большой базе это минуты, у каждого этапа проверки предел 30 минут. Человек видит, что программа не запустилась, открывает её снова и получает «Программа уже запущена… Переключитесь на её окно». Если снять процесс, следующий запуск начнёт полную проверку заново.

**Решение.**
- На главном потоке остаются выбор папки и первый замок, поэтому `Start::Busy` и ошибка папки работают как сейчас. Признак `previous` для `Updates::new` вычислять там же, до подготовки.
- В `setup` для `Start::Ready` запускать фоновую задачу через `tauri::async_runtime::spawn`. Порядок прежний: `vps::recover` → `vps::resolve` (при смене папки — новый замок) → журнал, `support::initialize`, `install_crash_report` → `launch::start` → `support::started`. Затем задача записывает замок, журнал и `Running` в `Desktop`, регистрирует `Network` и только после этого отправляет создание окна через `run_on_main_thread`.
- Задача не ждёт главный поток. Иначе выход, который сам ждёт задачу, зависнет вместе с ней. Поэтому окна из неё напрямую через `build()` не создавать.
- Новый модуль `apps/desktop/src-tauri/src/startup.rs`: `pub(super) async fn drive<T>(work: impl Future<Output = T>, delay: Duration, slow: impl FnOnce()) -> T` один раз вызывает `slow`, если работа длится дольше `delay` (1,5 с); `pub(super) fn show(app: &AppHandle)` открывает окно состояния.
- Окно состояния: метка `startup`, страница `apps/desktop/src-tauri/src/startup.html` (новый) через `include_str!` и `register_uri_scheme_protocol`. Метки нет в `capabilities`, прав у окна нет. Главное окно сначала создать и показать, потом закрыть `startup`: закрытие последнего окна завершает программу.
- Пока идёт подготовка, `CloseRequested` окна `startup` и `ExitRequested` без кода отменять. Для ⌘Q, который отменить нельзя, `shut_down` ждёт `JoinHandle` подготовки из нового поля `Desktop`, затем останавливает сервер. Начатое восстановление или миграция не обрываются.
- Ошибки: прежние ветки `recovery::offer` и `startup_failed`, окно `startup` перед ними закрыть после показа диалога. `Start::ReturnFailed` из 7.5 становится ошибкой этой задачи: сначала открыть журнал в его `log_dir`, потом показать `return_failure(&code)` с путём.

**Решение владельца:** вид окна состояния. По умолчанию: 420×180, без кнопок, светлая и тёмная тема по системе, бегущая полоса. Заголовок «MyWork», текст «Готовим базу мастерской», ниже «После сбоя или восстановления это может занять несколько минут. Не выключайте компьютер.».

**Не менять:** главное окно, его права и хранилище; порядок «замок → возврат → открытие базы».

- [x] Тест: `startup.rs`, `slow_preparation_reports_once_and_fast_one_stays_silent` — работа ждёт `oneshot`, задержка 50 мс: `slow` вызван один раз, результат получен после сигнала. Готовая сразу работа `slow` не вызывает. Ошибка подготовки возвращается как есть.
- [x] Тест: `lib.rs`, дополнить `the_window_rights_reach_only_the_embedded_server` — в `windows` только `MAIN_WINDOW`, метка `startup` туда не входит.
- [x] Исправление: подготовка в фоне и выход.
- [x] Исправление: окно состояния.
- [x] Проверки из `apps/desktop/src-tauri`: `cargo test startup`, `cargo test launch::`, `cargo test recovery`, `cargo clippy --all-targets -- -D warnings`.
- [x] Ручная проверка на Mac с отдельной папкой данных (`portable.txt` рядом с программой вне пакета) и временной задержкой 10 с, не коммитить: окно состояния появилось, после подготовки сменилось главным; ⌘Q во время ожидания завершает процесс после этапа; быстрый запуск окно состояния не показывает; повреждённая база даёт прежний выбор копии.
- [x] Коммит: `Показывать окно состояния, пока MyWork проверяет или восстанавливает базу`

**На Mac / вне Mac.** Создание окна через цикл событий на Windows (WebView2) и Linux (WebKitGTK) проверить вручную: долгий запуск, быстрый запуск, закрытие окна состояния.

**Готово, когда** при подготовке дольше 1,5 секунды человек видит окно с объяснением, а при обычном запуске ничего не изменилось.

### 8.10. Обновления программы

**Важность:** средняя · **Зависит от:** — · **Находки:** desktop-print-updates-01, ui-settings-b-02, ui-settings-b-08, x-ui-architecture-03

**Где:** `apps/desktop/src-tauri/src/updates/mod.rs:32-56` (`Offer`), `:253-265` (`check_update`); `apps/ui/src/lib/platform/updates.ts:36-37`; `apps/ui/src/lib/settings/updates.svelte.ts:117-164` (`fetchRelease`, `search`), `:217-230` (`download`); `apps/ui/src/lib/settings/UpdateNotices.svelte:17-59`; `apps/ui/src/lib/settings/RoleEditDialog.svelte:91-103` (`remove`); `apps/ui/src/lib/app/entity-editor.svelte.ts:321-344` (`run`); `apps/ui/src/lib/api/order-events.ts:44-85`; `apps/ui/vite.config.ts:12-19`; `docs/updates.md:14`.

**Что не так.**
- Фоновая проверка раз в сутки стирает уже скачанный и проверенный пакет до ответа GitHub. Без интернета готовое обновление пропадает, с интернетом скачивается заново каждый день.
- Уведомление «Доступно обновление» исчезает при первом переходе между разделами и больше не показывается.
- Страница, открытая в браузере или на телефоне до обновления сервера, продолжает работать старым кодом и ничего не сообщает.
- Удаление роли, которую изменил другой администратор, каждый раз отвечает конфликтом: окно не перечитывает роль.

**Решение: пакет.**
- `check_update` под блокировкой `task` сначала ждёт `github::check`, потом меняет предложение. При ошибке прежнее остаётся, при `None` сбрасывается. Чистая функция `Offer::renew(old: Option<Offer>, package: Package) -> Offer` переносит `ready`, если `Package::manifest` совпал, иначе `ready = None`.
- Команда возвращает `Option<Found>`, где `Found { #[serde(flatten)] release: Release, ready: bool }`. В `Release` поле не добавлять: он сохраняется в квитанции и `localStorage`.
- `fetchRelease` до ответа меняет только `prefs.at` и `prefs.current`. После успеха берёт `ready` из ответа, в `prefs.release` пишет выпуск без этого поля. При ошибке `release`, `ready`, `checked` и `cached` прежние. `search` и `download` не вызывают `receive`, если `ready` уже `true`.

**Решение: уведомления.**
- В эффекте читать `const onAbout = $derived(page.url.pathname === about)` вместо самого адреса.
- В браузере (не Tauri) использовать `updated` из `$app/state`. При `updated.current` — постоянное уведомление «MyWork на сервере обновился. Сохраните правки и перезагрузите страницу.» с действием «Перезагрузить». Действие вызывает новую `reloadForUpdate(reload = () => location.reload()): Promise<boolean>` в `apps/ui/src/lib/settings/page-version.ts` (новый): сначала `settleQueues()`, при отказе — `ru.updates.unsaved` без перезагрузки. Сама страница никогда не перезагружается.
- `order-events.ts`: `export function onReconnect(run: () => void): () => void`, вызывается на `ready` после обрыва, но не при первом подключении. `UpdateNotices` вызывает по нему `updated.check()`. Запасной путь — `version: { pollInterval: 15 * 60_000 }` в `sveltekit()`. Имена сверить с типами установленного `@sveltejs/kit` 3.2.0. `no-store` для `version.json` сервер уже ставит.

**Решение: роль.** Удалять через `editor.run(async (version) => { await deleteRole(rec.id, version); return editor.record; }, { expectedVersion: editor.record.version })` после `flush()`. При конфликте `run` перечитает роль и вернёт ошибку без повтора. Текст об изменении показывать при `current_version` в ответе, отказ «есть пользователи» оставить как есть.

**Не менять:** сравнение версий `outdatedSide` в настольной программе и проверку подписи.

- [x] Тест: `updates/tests.rs`, `repeated_check_keeps_verified_bytes_of_the_same_package` — `renew` с тем же манифестом сохраняет байты, с другой версией или подписью `verified()` возвращает ошибку.
- [x] Тест: `apps/ui/src/lib/settings/updates.test.ts`, «фоновая проверка не теряет скачанный пакет» — после `ready` вторая проверка через сутки с ошибкой: `ready` остаётся `true`, `install(true)` вызывает `install_update`. Второй случай: та же версия и `ready: true` — ровно один `download_update`.
- [x] Тест: `apps/ui/src/lib/settings/UpdateNotices.test.ts` (новый): переход `/orders` → `/clients` сохраняет уведомление, «О программе» закрывает; при `updated.current` в браузере есть «Перезагрузить», при отказе `settleQueues()` перезагрузки нет; в Tauri уведомления о странице нет.
- [x] Тест: `apps/ui/src/lib/api/order-events.test.ts` — `onReconnect` не вызывается на первом `ready` и один раз вызывается после обрыва.
- [x] Тест: `apps/ui/src/lib/settings/roles-page.test.ts`, «после конфликта удаления роль перечитывается, удаление подтверждают заново» — `deleteRole` вызван один раз, в окне новое имя; второе подтверждение вызывает `deleteRole(id, 2)`.
- [x] Исправление пакета. Коммит: `Сохранять проверенный пакет обновления при повторной проверке`
- [x] Исправление уведомлений и строки `docs/updates.md:14`. Коммит: `Сообщать об обновлении в браузере и не терять уведомление при переходах`
- [x] Исправление роли. Коммит: `Перечитывать роль после конфликта при удалении`
- [x] Из `apps/desktop/src-tauri` выполнены тесты `updates::`, из `apps/ui` прошли `npx vitest run src/lib/settings src/lib/api/order-events.test.ts` и `npm run check`.
- [x] Из `apps/ui` выполнить `npx playwright test updates` после сборки.

**Готово, когда** скачанный пакет остаётся готовым к установке до закрытия программы, открытая в браузере страница предлагает перезагрузку после обновления сервера, а роль после конфликта удаляется со второго подтверждения.

### 8.11. Сообщения и временные файлы

**Важность:** мелкая · **Зависит от:** 8.5, 8.9 · **Находки:** desktop-main-04, desktop-main-05, desktop-main-06, desktop-print-updates-04

**Где:** `apps/desktop/src-tauri/src/order_file.rs:57-74`, `:169-180`; `apps/desktop/src-tauri/src/lib.rs:315-325` (`on_navigation`), `:390-396` (`open_in_system`); `apps/desktop/src-tauri/src/navigation.rs`; `apps/desktop/src-tauri/src/support.rs:383-475` (`history`, `load`), `:686-728` (`support_read`); `apps/desktop/src-tauri/src/support/transcript.rs:446-460` (`files`, `load_files`); `apps/desktop/src-tauri/src/print/cups.rs:10-27`, `:179-274` (`send`, `TempPdf`, `create_new`).

**Что не так.**
- Копии PDF и BRD для просмотра лежат в общей временной папке. После сбоя или снятия процесса документы клиентов там остаются, программа о них уже не знает.
- Если в macOS или Linux нет программы для звонков или почты, кнопка «Позвонить» ничего не делает и ничего не сообщает.
- Одна мимолётная ошибка чтения журнала остаётся предупреждением во всех отчётах до перезапуска и затирает сведения о настоящей потере записи.
- Временный PDF для печати создаётся собственным кодом на 55 строк, хотя то же делает `tempfile`, уже используемый рядом.

**Решение.**
- Просмотр: `download` получает папку `<папка данных>/order-previews` (`Network::vps_dir()`), создаёт её с правами 0700 на Unix и кладёт копию через `tempdir_in`. Новая `pub(super) fn clear_previews(data: &Path)` удаляет только содержимое этой папки. Вызывать при запуске после захвата замка окончательной папки, до сервера. Если на месте папки ссылка, не трогать её. Занятый файл — предупреждение в журнале без имени, следующая попытка при следующем запуске. В резервные копии папка не попадает: они берут базу и `attachments`.
- Ссылки: `open_in_system(app: &AppHandle, url: &Url)` открывает через `spawn_blocking`. На Linux — `open::that_detached_with_timeout` со сроком 3 с, на остальных — `that_detached`. При ошибке на macOS и Linux — неблокирующий диалог с текстом `navigation::missing_program(scheme: &str) -> &'static str` для `tel`, `mailto` и веб-адреса. На Windows сообщение показывает сама система, второго не добавлять. Адрес и номер не писать ни в журнал, ни в диалог.
- Журнал: поле `warning` оставить потерям при записи и неудачной уборке. Ошибки чтения возвращать списком: `load() -> io::Result<(Vec<Stored>, Vec<String>)>`, так же `history`; `files` и `load_files` дополняют переданный список. `support_read` добавляет их в `notices`. Предупреждения прежней папки из `source.load()` дают «Журнал до возврата с VPS прочитан частично.». `pending` список не показывает. `Archive::incomplete` не менять.
- Печать: `tempfile::Builder::new().prefix("mywork-print-").suffix(".pdf").tempfile_in(std::env::temp_dir())`, запись и `flush`. Результат `output(…)` сохранить, вызвать `file.close()` и при ошибке записать прежнее предупреждение, потом разбирать результат. Удалить `TempPdf`, `create_new`, `TEMP_TRIES`, их импорты и два теста к ним.

- [x] Тест: `order_file.rs`, `startup_removes_previews_left_by_a_previous_run` — `order-previews/MyWork-old/order-document.pdf` удалён, соседний `mywork.db` на месте, вызов без папки проходит.
- [x] Тест: `navigation.rs`, `a_failed_system_link_names_the_missing_program` — для `tel`, `mailto` и `https` тексты разные.
- [x] Тест: `support.rs`, `a_read_warning_disappears_once_the_journal_is_readable` — файл `{` с правильным именем в `support-desktop/commands` даёт предупреждение, после удаления файла его нет. Предупреждение о неудачной записи остаётся и после чтения с ошибкой.
- [x] Печать: в `lp_prints_a_temporary_copy_that_is_removed_after_lp_exits` добавить проверку имени (`mywork-print-….pdf`) и прав 0600 во время работы `lp`.
- [x] Исправления просмотра, ссылок и журнала. Коммит: `Убирать копии просмотра и сообщать об отказе системной программы и журнала`
- [x] Замена временного PDF. Коммит: `Создавать временный PDF для печати через tempfile`
- [x] Проверки из `apps/desktop/src-tauri`: `cargo test order_file`, `cargo test navigation`, `cargo test support`, `cargo test print::`, `cargo clippy --all-targets -- -D warnings`.

**На Mac / вне Mac.** Тексты, уборку, журнал и печать проверяют тесты на Mac. Вручную остаются отказ `tel:` на Linux без обработчика, отсутствие второго сообщения на Windows и удаление файла, который там держит просмотрщик.

**Готово, когда** после снятого процесса следующий запуск удаляет копии документов, отказ звонка или письма виден сотруднику, а отчёт не повторяет исправившуюся ошибку чтения.

### 8.12. Атомарная запись файлов и отпечаток сертификата

**Важность:** мелкая · **Зависит от:** 7.11, 8.2, 8.8 · **Находки:** x-dup-rust-02, x-dup-rust-11

**Где:** `apps/desktop/src-tauri/src/network/mod.rs:156-172` (`Settings::save`); `apps/desktop/src-tauri/src/vps/profile.rs:252-265` (`Profile::save`); `apps/desktop/src-tauri/src/vps/return_local.rs:74-91` (`save`); `apps/desktop/src-tauri/src/updates/receipt.rs:62-75` (`save`); `apps/desktop/src-tauri/src/launch.rs:207-232` (`remember_port`); `apps/desktop/src-tauri/src/geometry.rs:252-262` (`flush`); `apps/desktop/src-tauri/src/network/lan.rs:93-98`; `apps/desktop/src-tauri/src/network/host.rs:110`.

**Что не так.** Одна и та же запись «временный файл, сброс на диск, замена» повторена в настольной программе шесть раз, и копии отличаются. `local.json` и положение окна пишутся без сброса на диск. Если питание пропало сразу после записи порта, `local.json` остаётся пустым: программа его не перезаписывает, порт каждый раз новый, а вход и виды таблиц не сохраняются, пока файл не удалят вручную. Отпечаток сертификата тоже считают две одинаковые функции.

**Решение.**
- Новый модуль `apps/desktop/src-tauri/src/files.rs`: `pub(crate) fn replace_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()>` по образцу `Settings::save`: `NamedTempFile::new_in` в папке файла, `write_all`, `sync_all`, `persist`, на Unix сброс каталога.
- Перевести на неё шесть мест из списка. В `return_local.rs` — только ветку с `persist`. В `receipt.rs` оставить `create_dir_all` перед вызовом. Тексты и коды ошибок остаются у вызывающих. `geometry::flush` пишет только при смене режима окна и закрытии, сброс на диск его не замедлит заметно.
- Удалить `lan::fingerprint` и импорт `sha2` в `lan.rs`, вызывать `super::fingerprint`.

**Не менять:** места с `persist_noclobber` (метка `LOCAL`, `lan::export`, `phone_tls.rs`, `support/save.rs`, `tls::identity` из 8.2), там замена запрещена намеренно. Отказ `remember_port` перезаписывать неразобранный файл. Запись `crash.txt` и `crates/mw-core`: настройки копий правит этап 5.

- [x] Тест: `files.rs`, `replace_synced_replaces_whole_file` — файл заменён целиком; если на месте цели каталог, возвращается ошибка и временных файлов в папке нет. Сам сброс на диск тестом не проверить.
- [x] Исправление: общая запись и шесть вызовов.
- [x] Исправление: один отпечаток. Отдельный тест не нужен, вид отпечатка закрепляют тесты `network/tests`.
- [x] Проверки из `apps/desktop/src-tauri`: `cargo test files::`, `cargo test launch::`, `cargo test geometry`, `cargo test vps::`, `cargo test updates::`, `cargo test network::`, `cargo clippy --all-targets -- -D warnings`.
- [x] Коммит: `Записывать настройки этого компьютера одной надёжной функцией`

**На Mac / вне Mac.** Сброс каталога выполняется только на Unix. Замену существующего файла на Windows подтвердит CI тем же тестом.

**Готово, когда** `rg "fs::rename" apps/desktop/src-tauri/src` находит только запись `crash.txt` в `lib.rs`, а `fn fingerprint` в `network/` одна.

## Завершение этапа

- [x] Проверки этапа целиком. Из корня и отдельно из `apps/desktop/src-tauri`, с `MW_TEST_PG_URL` для PostgreSQL: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo check --workspace && cargo test --workspace`. Из `apps/ui`: `npm run verify && npm run test:e2e`. Лицензии: `cargo deny check licenses` из корня и `npm run licenses` из `apps/desktop`.
- [ ] CI на Windows и Linux прошёл для последнего коммита этапа, в том числе тесты поиска в сети (8.1) и замены файла (8.12).
- [ ] Ручная проверка двух копий программы на Mac, хост и рабочее место с отдельными папками данных: вход, список, фото, скачивание файла, закрытие во время загрузки.
- [x] Итог этапа записан в журнал: что проверено, что осталось непроверенным. Отдельно перечислить Windows и Linux: окно состояния (8.9), кэш фото (8.6), отказ системной программы (8.11), порты (8.8).
