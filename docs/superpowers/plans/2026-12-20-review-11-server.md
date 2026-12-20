# Этап 11. Сервер: поведение и скорость

> После этапа поиск находит номера так, как их набирают, касса и отчёты не перечитывают всю историю ради одной страницы, а обновление программы не держит запуск на больших базах. Заодно закрыты мелкие расхождения в документах, входе, правах и разборе запросов. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- Задачи на скорость начинаются с замера: числа запросов к БД или прочитанных строк, не секунд. Числа «до» и «после» запиши в журнал. Если порог из задачи не достигнут, закрой эту часть записью в журнале без правки кода.
- Помощники замера создаются в 11.1 в `crates/mw-core/tests/common/mod.rs`, остальные задачи ими пользуются.
- В тестах у SQLite в памяти одно соединение. Внутри снимка или транзакции читай только через `tx`: обращение к `self.db` зависнет.
- Проверки БД запускай с `MW_TEST_PG_URL`, иначе PostgreSQL не проверяется.

### 11.1. Поиск по цифрам и коду страны

**Важность:** средняя · **Зависит от:** 5.13 · **Находки:** domain-text-01, domain-text-02, core-clients-03, x-performance-06

**Где:** `crates/mw-domain/src/search.rs:61-178` (`search_tokens`, `index_text`), `crates/mw-domain/src/phone.rs`, `crates/mw-core/src/clients.rs:842-887` (`phone_suggestion_ids`), `crates/mw-core/src/search_index.rs:119-288` (`reindex_devices`, `reindex_all`, `ensure_index`, `Core::reindex_search`), `crates/mw-core/src/core.rs:87-94` (`Core::open`), `:291` (`begin_write_checked`), `crates/mw-server/src/server.rs:274` (`Server::serve`), `crates/mw-server/src/transfer.rs:66`, `docs/development/backend.md:16-18`.

**Что не так.**
- Запрос «1234 5678» превращается в «12345678», а в индексе поля «SN 1234 5678» такой склейки нет. Заказ не находится, хотя текст набран точно. То же с «8 921 765-43-21» внутри комментария и с «12.34.56» внутри поля.
- Клиент записан как «+7 921 123-45-67». Список клиентов и заказов не находит его по «8 921 123», а подбор при приёме находит.
- Переиндексация не пересчитывает `phone_key`, хотя `backend.md` это обещает. Дефект скрытый: проявится при первой правке нормализации номеров.
- При смене версии индекса `Core::open` читает таблицы целиком в одной транзакции. Порт открывается после этого: на большой базе программа долго не запускается, а проверка обновления VPS (30 попыток) срывается.

**Решение.**

Переиндексация:
- Проход — свободная функция в `search_index.rs` над `&DatabaseConnection` и `Option<&RestartCheck>`, транзакции через `begin_write_checked` (сделать `pub(crate)`): `ensure_index` работает до создания `Core`. Порции по `REINDEX_CHUNK = 200` строк, курсор `id > последнего`: клиенты, заказы, склад. Телефоны и совместимые устройства читать только для номеров порции. Отличающиеся строки обновлять построчно, как сейчас; `version` и `updated_at` не менять.
- Порция читается и пишется в одной транзакции записи. Писатель в обеих СУБД один, поэтому правка сотрудника либо сохранится раньше и попадёт в чтение порции, либо дождётся её и сама запишет новый индекс.
- Версию записывает последняя транзакция. После обрыва работа начнётся сначала, готовые строки не перезапишутся.
- У клиентов дополнительно сверять `client_phones.phone_key` и `clients.phone_key` (по первому номеру, как в `insert_client`).
- `Core::open` (`ensure_index`) ждёт пересчёта, только если версии в базе нет или она вне `SEARCH_INDEX_COMPATIBLE..=SEARCH_INDEX_VERSION`. Новая `pub const SEARCH_INDEX_COMPATIBLE: i64 = 9` (выпуски с 0.2.3): с этой версии заполнены все ключи фильтров, сортировки и имён. У базы старше, например из давней копии, фоновый пересчёт на время скрыл бы записи из фильтров и подбора клиента, поэтому она обновляется до открытия, как сейчас.
- `pub async fn refresh_search_index(&self) -> Result<Option<ReindexStats>, CoreError>` — тот же проход для работающего сервера: пауза 20 мс между порциями, чтобы другие записи получали блокировку, перед каждой проверка `self.shutdown`. `None` — версия уже текущая или работу прервала остановка.
- `Server::serve` запускает `refresh_search_index` через `spawn_background` рядом с `spawn_draft_cleanup`. В `tracing` — начало, итоговые числа, ошибка. После ошибки (например, база занята дольше `busy_timeout`, 5 с) повторить через минуту, ожидание прерывает `shutdown_token`.
- `crates/mw-server/src/transfer.rs:66`: после `Core::open` источника дождаться `refresh_search_index()`. Сервер с этой копией не запускается, а укороченные ключи из 5.13 нужны до записи в PostgreSQL.
- Пока фоновый пересчёт идёт, ещё не обработанная строка находится по всем прежним запросам: новый `search_tokens` даёт тот же токен или его часть. Новые написания чисел начинают находиться по мере обработки.

Нормализация, одним увеличением `SEARCH_INDEX_VERSION` (после 5.13 это 11):
- `index_text`: в каждом поле найти максимальные серии подряд идущих слов из цифр и `+-().`. Если в серии не меньше `MIN_PHONE_DIGITS` цифр, добавить цифры всей серии. Отдельное слово с разделителями — как сейчас, повторы не добавлять. Ветка «всё поле похоже на телефон» становится частным случаем.
- `is_numeric_word` не менять: с точкой в этом наборе запрос «дисплей 10.5» стал бы искать «105».
- Новая `pub fn mobile_without_code(digits: &str) -> Option<&str>` в `phone.rs`: остаток после 7 или 8, если он начинается с 9. Использовать в `phone_suggestion_ids` вместо `mobile_with_code` и в `search_tokens`.
- `search_tokens` убирает код страны у запроса, похожего на телефон, если в нём есть знаки кроме цифр или цифр не меньше семи. Голое «89123» остаётся как есть: это может быть номер заказа.

**Не менять:** ожидание ответа в `deploy/vps/vps.py`. После обновления с 0.2.3 и новее запуск не ждёт пересчёта, увеличивать срок незачем.

- [x] Помощники в `crates/mw-core/tests/common/mod.rs`: `logged_core(t: &TestCore) -> (Core, QueryLog)` на `set_metric_callback` (образец — `crates/mw-core/tests/stock_compatibility.rs:216`), `QueryLog::take() -> Vec<Statement>`, `QueryLog::rows(db) -> usize` (повторяет записанные SELECT и складывает число строк), `copy_orders(t, sample, count) -> Vec<i64>` (копии строк `orders` и `order_devices` пачками, уникальные поля — `None`).
- [x] Замер: 1 200 заказов и 1 200 клиентов, старая версия индекса. Сколько строк (`QueryLog::rows`) читает `Core::open` и какие SELECT из `orders`, `clients`, `client_phones`, `stock_items` идут без `LIMIT` и `IN`. Если таких нет, часть о порциях закрыть.
- [x] Тесты в `crates/mw-core/tests/search_index.rs` через `cores()`, сохранённая версия 9:
  - `open_does_not_reindex`: после `Core::open` версия и испорченный `search_text` прежние;
  - `refresh_reads_in_chunks`: после `refresh_search_index` все ключи верны, версия записана, среди SELECT из `orders`, `clients`, `client_phones`, `stock_items` и `stock_compatibility` нет запросов без `LIMIT` и `IN`;
  - `refresh_restores_phone_keys`: испорченные ключи восстановлены, `find_clients_by_phone` находит клиента;
  - `refresh_keeps_a_concurrent_edit`: 450 клиентов с испорченным индексом, `tokio::join!` пересчёта и `update_client` с новым именем у последнего; он находится по новому имени и не находится по прежнему;
  - `refresh_stops_on_shutdown`: после `wait_background` возвращает `None`, версия прежняя; новый `Core` на той же базе доводит пересчёт до конца.
- [x] Тест в `crates/mw-server/tests/server.rs`: `serve_refreshes_a_stale_search_index`.
- [x] Порции и фоновый запуск. Существующие тесты с версиями 1, 2, 4, 6 и 8 проходят без изменений. В разделе «Поиск» в `docs/development/backend.md` описать фоновый пересчёт и правило: если правка меняет ключ, по которому фильтруют, сортируют или сопоставляют записи, поднять и `SEARCH_INDEX_COMPATIBLE`.
- [x] Коммит: `Пересчитывать поисковый индекс порциями после запуска сервера`
- [x] Тесты: в `search.rs` расширить `every_query_token_is_found_in_index_of_same_text` проверкой поля `"SN {q} конец"` и значением `12.34.56`; `phone_query_drops_country_code_before_mobile_code`: «8 921 123» и «+7 921 123» → `921123`, «8 812 123» → `8812123`, «89123» → `89123`. В `crates/mw-core/tests/orders_list.rs`: `search_finds_spaced_number_inside_field`. В `crates/mw-core/tests/clients.rs`: `list_search_matches_partial_phone_with_other_country_code` в обе стороны.
- [x] Правка нормализации и новая версия с пояснением в описании константы. `SEARCH_INDEX_COMPATIBLE` остаётся 9.
- [x] Проверки: `cargo test -p mw-domain`, `cargo test -p mw-core --lib search_index`, `cargo test -p mw-core --test search_index --test clients --test orders_list --test stock_compatibility --test transfer`, `cargo test -p mw-server --test server`.
- [x] Коммит: `Находить числа внутри полей и номера с другим кодом страны`

**Готово, когда** после обновления с 0.2.3 и новее сервер отвечает сразу, индекс пересчитывается в фоне, а номер находится в том виде, в каком его набрали.

### 11.2. Журнал кассы на больших периодах

**Важность:** средняя · **Зависит от:** 11.1 (помощники замера) · **Находки:** f-cash-reports-01, x-performance-05

**Где:** `crates/mw-core/src/cash/read.rs:45-100` (`Balance`, `balances`), `:153-176` (`matches`), `:195-250` (`Overview`), `:355-447` (`Core::cash_snapshot`).

**Что не так.** Ради страницы в 100 строк сервер читает все операции периода порциями по 512 и заново считает итоги. При 100 000 операций за всё время каждая страница — около 200 запросов. Открытая касса повторяет это после изменений заказов и при возврате в окно. Суммы верны, растёт только работа.

**Решение.**
- Итоги, разбивки, `selected` и `total` считать из одного сгруппированного запроса по `kind, point_id, target_point_id, method, estimated, category, employee` с `CAST(SUM(amount) AS BIGINT)` и `COUNT(*)`. Новая структура `Turnover` и `async fn turnovers(tx, query) -> Result<Vec<Turnover>, CoreError>` рядом с `balances`.
- Все фильтры, кроме поиска, — это поля группировки. Поэтому `selected` и `total` получаются отбором тех же групп в Rust, второй запрос не нужен.
- Начальный остаток первого дня (`kind = opening AND day = from`, `before = true`) выбирать отдельным вызовом `turnovers`. Не помещай дату в `CASE` внутри `GROUP BY`: в PostgreSQL одинаковые параметры в SELECT и GROUP BY считаются разными выражениями.
- Разбор групп — через `Overview::collect_balance` и прежние правила `by_category` и `by_employee` (без строк `before`).
- Страница без поиска: те же фильтры в `WHERE`, `ORDER BY day DESC, id DESC`, `LIMIT/OFFSET`. `method = unknown` — это `IS NULL`.
- При непустом поиске и при `export = true` остаётся проход порциями. Фильтры, кроме поиска, перенести в `WHERE`; проход считает `selected`, `total` и строки, но не общие итоги.
- Всё читать в одном `read_snapshot`.

**Не менять:** контракт `CashBook`, `opening()` и интерфейс кассы. Частые обновления объединяет 11.4.

- [x] Замер и тест `cash_book_page_does_not_scan_the_period` в `crates/mw-core/tests/cash.rs` через `cores()`: 3 000 операций разных видов в двух точках, `limit = 50` без поиска. Число SELECT такое же, как на 30 операциях (сейчас не меньше шести порций). Порог: разница больше двух запросов.
- [x] Тест `cash_book_sql_totals_match_full_scan`: приход, расход, перемещение, возврат, операция без способа оплаты, начальный остаток в первый день и до периода. Для всей сети, точки и «Без точки», без фильтров и с каждым из `kind`, `method`, `category`, `employee` значения `totals`, `selected`, `total` и `by_*` равны посчитанным вручную.
- [x] Исправление.
- [x] Проверки: `cargo test -p mw-core --test cash --test report_xlsx`, `cargo test -p mw-api --test cash`.
- [x] Коммит: `Считать итоги кассы запросом к базе вместо чтения всего периода`

**Готово, когда** число запросов страницы кассы без поиска не зависит от числа операций, а суммы прежние.

### 11.3. Переименование частого значения справочника

**Важность:** средняя · **Зависит от:** 11.1 (помощники замера) · **Находки:** core-clients-05, x-performance-04

**Где:** `crates/mw-core/src/dictionaries_rewrite.rs:212-283` (`Core::rewrite_dictionary_values`), `crates/mw-core/src/orders/update.rs:294-869` (`update_order_in`), `crates/mw-core/src/orders/devices/change.rs:39-80` (`touch_where`), `crates/mw-core/src/audit.rs:265` (`write_audit_batch`).

**Что не так.** Замена значения «и в заказах» правит каждый заказ полной правкой: чтение, UPDATE, устройство, журнал, повторное чтение. Всё идёт в одной транзакции записи, а запрос ограничен 30 секундами. Если не успеть, всё откатывается, и повтор даст то же самое. Остальные записи в это время ждут. Время аудит не измерял, обе находки имеют вердикт uncertain.

**Решение** (если замер подтвердит).
- Пакетный путь для видов `DeviceType`, `Brand`, `Color`, `Completeness`, `Condition`, `Malfunction`, `WorkDone`: новый файл `crates/mw-core/src/orders/rewrite.rs`, метод `rewrite_order_field(&self, tx, actor, kind, rows: Vec<(i64, String)>) -> Result<u64, CoreError>`, где `rows` — номер заказа и новое значение.
- Порция — `ID_CHUNK` заказов: загрузить модели, подставить обрезанное значение, пересчитать `search_text` и ключи через `order_search_text` и `set_order_keys`. Затем один UPDATE: значение, его ключ и `search_text` через `CASE id`, `version + 1`, `updated_at`.
- Журнал — `write_audit_batch` с тем же действием `order.updated`, сводкой «Изменено: … (из справочника)» и `details.changes`, что у обычной правки. Названия полей и подписи взять из `update_order_in`.
- Для типа, бренда и цвета один раз на порцию обновить версии устройств: новая `touch_many(tx, ids: &[i64])` поверх `touch_where`.
- Заказы, у которых после обрезки пробелов значение не изменилось, пропускать. Версию в условии UPDATE не сверять: блокировка записи уже взята.
- Одна транзакция на всю замену сохраняется.

**Не менять:** гарантию, запчасть клиента, источник клиента и тип запчасти. У них свои правила, они идут прежним путём.

- [x] Замер в `crates/mw-core/tests/dictionary_rewrite.rs`: 1 200 копий заказа с брендом «samsung» и 1 200 с другим, `rename_dictionary_item_everywhere` с `in_orders = true`. Записать число запросов на один изменённый заказ. Порог: 4 и больше. При 8 000 заказов и 1 мс на запрос это уже весь срок в 30 секунд. Меньше четырёх — закрыть задачу записью в журнале.
- [x] Тест `rename_in_orders_uses_bounded_queries` на тех же данных: не больше 60 запросов на всю замену. Версии 1 200 заказов выросли на 1, у каждого одна запись `order.updated` с «(из справочника)», `brand_key` и `search_text` обновлены, заказы другого бренда не тронуты.
- [x] Исправление.
- [x] Проверки: `cargo test -p mw-core --test dictionary_rewrite --test catalogs --test devices`.
- [x] Коммит: `Заменять значение справочника в заказах пачками`

**Готово, когда** число запросов замены зависит от числа порций, а история и версии заказов прежние.

### 11.4. Обновление списка заказов на рабочих местах

**Важность:** средняя · **Зависит от:** — · **Находки:** x-performance-03

**Где:** `apps/ui/src/routes/(app)/orders/+page.svelte:165-172`, `apps/ui/src/routes/(app)/stock/+page.svelte:259-267`, `apps/ui/src/lib/reports/StockReport.svelte:72-78`, `apps/ui/src/routes/(app)/cash/+page.svelte:125-143`, `apps/ui/src/lib/api/order-events.ts` (`watchListChanges`).

**Что не так.** На каждое сетевое событие список заказов и склада сразу перечитывает все прокрученные строки порциями по 500. Событие, пришедшее во время чтения, запускает ещё один полный проход. Мастер сохраняет пять полей подряд — пять рабочих мест с 1 000 строк делают десятки лишних запросов. Касса события объединяет, но её таймер каждое новое событие перезапускает: при непрерывном потоке обновление откладывается без конца.

**Решение.**
- Новый помощник `apps/ui/src/lib/app/batched.ts`: `batched(run: () => void, wait = 300): { call: () => void; cancel: () => void }`. Первый вызов запускает таймер, следующие до срока ничего не меняют.
- Подписки `watchListChanges` в списке заказов, списке склада и отчёте по складу вызывают `call`, при закрытии — `cancel`.
- В кассе заменить собственный таймер на `batched(() => list.refresh(), 160)`. Обновление по фокусу окна оставить: без входа сетевых событий нет.
- Обновление после собственных действий остаётся немедленным.

**Не менять:** `createPagedList`, протокол событий и таймер в `reports/+page.svelte`: он уже не перезапускается. Передачу номеров изменённых заказов в событии не делать, это отдельный проект.

- [x] Замер в тесте `apps/ui/src/lib/orders/list.test.ts`: загружена 1 000 строк, пять событий `updated` за 100 мс. Записать число запросов страниц (сейчас до четырёх). Порог: больше двух.
- [x] Тест `apps/ui/src/lib/app/batched.test.ts` (новый, `vi.useFakeTimers`): пять вызовов за 100 мс дают один запуск через 300 мс; вызовы каждые 50 мс не откладывают запуск дальше 300 мс; после `cancel` запуска нет.
- [x] Исправление.
- [x] Проверки из `apps/ui`: `npx vitest run src/lib/app/batched.test.ts src/lib/orders/list.test.ts src/lib/api/order-events.test.ts`, `npm run check`.
- [x] Коммит: `Объединять сетевые события перед обновлением списков`

**Готово, когда** серия событий даёт одно обновление списка не позже чем через 300 мс после первого.

### 11.5. Отчёты: удалённые заказы и лишнее чтение

**Важность:** мелкая · **Зависит от:** 11.1 (помощники замера) · **Находки:** core-reports-01, core-reports-03, x-performance-07, x-performance-08, x-performance-09, core-reports-04

**Где:** `crates/mw-core/src/reports/moves.rs:115-215` (`Core::moves_report`), `crates/mw-core/src/reports/debts.rs:60-135` (`Core::debt_report`), `crates/mw-core/src/reports/orders.rs:430-623` (`report_rows`), `:660-735` (`order_report`, `report_with_rows`), `crates/mw-core/src/reports/stock.rs:94-148` (`totals`), `crates/mw-core/src/export/report.rs:314`.

**Что не так.**
- Отчёт о перемещениях считает удалённые заказы, остальные отчёты их исключают. Это ошибка, замер для неё не нужен.
- Он же загружает все перемещения периода целиком, чтобы показать 500, и просматривает весь журнал: индекса по действию нет.
- «Долги» читают по строке на каждый платёж всех рассчитанных заказов за все годы, каждый раз с именем клиента.
- Сводка по заказам выбирает неисправность, имя и телефон каждого клиента, хотя возвращает только суммы.
- Отчёт по складу на каждой странице обходит все операции порциями по 512.

**Решение.**
- Перемещения: условие `order_id IN (SELECT id FROM orders WHERE deleted_at IS NULL)`. Чтение курсором `(at, id)` порциями по 2 000 с колонками `id, at, order_id, user_name, details`. Счётчики маршрутов копить по ходу, строк оставлять не больше `MAX_ITEMS`. Порции и названия точек — в одном `read_snapshot`. Новая миграция с индексом `idx_audit_log_action_at` на `audit_log(action, at, id)`.
- Долги: вместо соединения с платежами — подзапрос `order_id, CAST(SUM(amount) AS BIGINT)` с `GROUP BY order_id`, образец в `crates/mw-core/src/cash/read.rs:89`. Имена клиентов — вторым запросом только для попавших в долги и сверку, порциями `ID_CHUNK`. Оба запроса в одном `read_snapshot`. Решение о долге остаётся за `calculate_settlement`, формулу в SQL не переносить.
- Сводка: параметр `details: bool` у `report_rows` и `report_with_rows`. При `false` вместо `malfunction`, `full_name`, `phone` выбирать пустые строки и не присоединять `client_phones`; порядок колонок сохранить. `false` передаёт только `order_report`, расшифровка и Excel — `true`.
- Отчёт по складу: порция 512 → 10 000. Итоги оставить в Rust: `SUM` в SQLite при переполнении завершает запрос ошибкой, а `accumulate` скрывает только один итог.

- [x] Тест `moves_report_skips_deleted_orders` в `crates/mw-core/tests/reports_moves.rs`: из двух перемещённых заказов один удалён; в `routes`, `items` и `total` остался второй. Исправление. Коммит: `Не считать перемещения удалённых заказов в отчёте`
- [x] Замер через `logged_core`, четыре части независимы:
  - перемещения: 2 500 записей `raw_move` среди 10 000 других записей журнала. Порог: SELECT из `audit_log` без `LIMIT`. Индекс добавлять, если `EXPLAIN QUERY PLAN` в SQLite показывает отбор не по действию;
  - долги: 1 000 рассчитанных заказов по три платежа и 10 должников. Порог: `QueryLog::rows` больше полутора строк на заказ выборки;
  - сводка: порог — в запросе к `orders` есть `malfunction` или `phone`;
  - склад: 3 000 операций. Порог: больше трёх SELECT из `stock_operations` на страницу, не считая запросов об отменах и открытых возвратах.
- [x] Тесты до исправления: `moves_report_reads_in_chunks` (2 500 перемещений, часть с повреждённым `details`: `total`, маршруты, 500 последних строк, `LIMIT` в каждом SELECT); `debt_report_sums_several_payments` в `crates/mw-core/tests/reports.rs` (три платежа с остатком, полная оплата двумя, переплата у того же клиента, заказ на сверку); `order_report_does_not_read_client_texts` там же; `stock_report_totals_overflow_keeps_rows` в `crates/mw-core/tests/stock_operations.rs` (две закупки около `i64::MAX / 2 + 1`, вставленные напрямую: `purchases = null`, строки и `total` на месте; закрепляет поведение, проходит и до правки).
- [x] Исправление подтверждённых частей.
- [x] Проверки: `cargo test -p mw-db`, `cargo test -p mw-core --test reports --test reports_moves --test report_xlsx --test order_settlements --test stock_operations --test stock_load_apply`.
- [x] Коммит: `Читать для отчётов только нужные строки и столбцы`

**Готово, когда** удалённые заказы не попадают в перемещения, а подтверждённые замером отчёты укладываются в пороги с прежними суммами.

### 11.6. Карта шкафов

**Важность:** мелкая · **Зависит от:** 9.9 (меняет `load` и тесты `StockMap`), 11.1 (помощники замера), 11.4 (`batched`) · **Находки:** core-stock-b-02, x-performance-10

**Где:** `crates/mw-core/src/stock/racks.rs:264-329` (`build`, `one`), `apps/ui/src/lib/stock/map/StockMap.svelte:74-112` (`load`, подписки), `apps/ui/src/lib/api/stock.ts` (`listStock`, `listStockRacks`).

**Что не так.** Чтобы посчитать позиции в ячейках, сервер загружает всю таблицу мест хранения и все выкупы, даже когда после правки нужен один шкаф. Открытая карта делает это на каждое событие склада и заказа. Пять сохранённых подряд полей на двух компьютерах с картой — до 30 запросов.

**Решение.**
- В `build` считать позиции в БД: `rack_id, shelf, cell, COUNT(*)` с `WHERE rack_id IN (переданные шкафы)` и `GROUP BY`. Запрос выкупов ограничить теми же номерами. Пустой список шкафов — без запросов.
- В `StockMap` один `batched(() => void load())` на обе подписки. Загрузка после действий пользователя и смены фильтра остаётся немедленной и отменяет отложенную.
- Новый вызов `load` отменяет предыдущий через `AbortController`. Сигнал передавать в оба `listStock` и в `listStockRacks`, которому нужен новый параметр `signal?: AbortSignal`. Отменённый запрос не показывать как ошибку. Проверку номера `ask` оставить.

- [x] Замер в `crates/mw-core/tests/stock_racks.rs`: 2 000 размещений в трёх шкафах, правка подписи одного шкафа. `QueryLog::rows` для `stock_places` — сейчас 2 000. Порог: больше числа ячеек шкафа. Тест `rack_update_reads_only_its_cells` утверждает, что строк не больше числа ячеек.
- [x] Тест в `apps/ui/src/lib/stock/map/StockMap.test.ts`: пять событий за 100 мс дают один вызов `listStockRacks`, смена фильтра загружает карту сразу. В файле `watchListChanges` заменён заглушкой — она должна отдавать обработчик тесту.
- [x] Исправление.
- [x] Проверки: `cargo test -p mw-core --test stock_racks --test stock_places`; из `apps/ui` — `npx vitest run src/lib/stock/map`.
- [x] Коммит: `Считать позиции карты шкафов в базе и объединять её обновления`

**Готово, когда** правка шкафа читает только его ячейки, а серия событий загружает карту один раз.

### 11.7. Файлы заказов и прерванные загрузки

**Важность:** мелкая · **Зависит от:** 2.7, 3.4 · **Находки:** core-attachments-03, x-error-handling-02, api-routes-a-02

**Где:** `crates/mw-core/src/attachments/folders.rs:295-537`, `crates/mw-core/src/attachments/mod.rs:491-534` (`add_order_attachment`), `crates/mw-core/src/attachments/drafts.rs:57-94`, `crates/mw-core/src/attachments/clients.rs:46-82`, `crates/mw-core/src/stock/photos.rs:80-139`, `crates/mw-core/src/attachments/logo.rs:189-250`, `crates/mw-core/src/mobile.rs:437-451` (`save_mobile_photo`, образец), `crates/mw-api/src/routes/folders.rs:128-177`.

**Что не так.**
- Рабочий файл кладётся на место до записи в журнал. Если база занята, сотрудник видит ошибку, повторяет загрузку и получает «Такое имя уже занято». При удалении файл исчезает без следа в журнале.
- Закрытая вкладка или тайм-аут бросает обработчик загрузки, но запись файла на диск продолжается. Снимок остаётся на диске и в копиях без строки в базе, удалить его из программы нельзя.
- Операции с рабочими папками блокируют потоки сервера: на одно скачивание — два обхода пути и два открытия файла.

**Решение.**
- `Core::run_detached<T>(&self, task: impl Future<Output = Result<T, CoreError>> + Send + 'static) -> Result<T, CoreError>` в `crates/mw-core/src/core.rs`: берёт `try_hold_api_access`, запускает через `spawn_background`, дожидается. Сбой задачи — `CoreError::Internal`. На него перевести `save_mobile_photo`.
- В `add_order_attachment`, `add_draft_attachment`, `add_client_attachment`, `add_stock_photo` и `set_firm_logo` проверка прав остаётся снаружи, прежнее тело уходит в `*_inner` под `run_detached`. Общую вставку не вводить: условия внутри транзакций разные.
- Рабочие файлы: `begin_write` раньше любого изменения на диске, тогда занятая база отказывает без последствий. Папку заказа (`order_folder`, `locate_order`) получить до `begin_write`: они читают через `self.db`. Добавление: диск, журнал, `commit`; при сбое журнала или `commit` удалить новый файл или пустую папку. Удаление: журнал, диск, `commit`; сбой диска откатывает журнал. `finish_order_file`, `create_order_directory` и `delete_order_file` выполнять под `run_detached`.
- Файловые вызовы в `read_order_file`, `order_subfolder`, `start_order_file`, `create_order_directory`, `delete_order_file` — внутри существующего `blocking`. `read_order_file` возвращает `(fs::File, u64)`, чтобы скачивание не читало длину повторно.

**Не менять:** удаление через `Drop`. При отмене во время `commit` оно стёрло бы файл уже сохранённой записи.

- [x] Тест в `folders.rs`, `mod tests`, через `all_backends()` с `#[cfg(test)]`-крючком `FAIL_WORKFILE_AUDIT` (образец — `FAIL_PATH_UPDATE` в `drafts.rs`): `failed_audit_leaves_no_work_file` — `finish_order_file` возвращает ошибку, файла нет, повторная загрузка с тем же именем проходит; `create_order_directory` не оставляет папку; `delete_order_file` при сбое журнала не удаляет файл.
- [x] Тест `aborted_upload_leaves_no_orphan_files` в `crates/mw-core/tests/attachments_upload.rs`, для SQLite — база в файле. Занять запись отдельной транзакцией, запустить загрузку в `tokio::spawn`, дождаться файлов, вызвать `abort()`, отпустить транзакцию, дождаться фоновых задач. Число файлов соответствует строкам `attachment`. Заказ, черновик, клиент, склад.
- [x] Исправление: `run_detached` и загрузки; затем рабочие файлы.
- [x] Проверки: `cargo test -p mw-core --lib attachments`, `cargo test -p mw-core --test attachments_upload --test order_folders --test stock_photos --test logo --test mobile --test clients_merge`, `cargo test -p mw-api --test attachments`.
- [x] Коммит: `Завершать прерванные загрузки и согласовать рабочие файлы с журналом`

**Готово, когда** ни сбой журнала, ни обрыв запроса не оставляют на диске файл, о котором программа не знает.

### 11.8. Документы и штрихкод

**Важность:** средняя · **Зависит от:** 3.7, 11.1 (помощники замера) · **Находки:** core-documents-01, core-documents-02, core-documents-03, core-documents-04, docs-gen-01

**Где:** `crates/mw-core/src/documents.rs:94-254` (`docs_error`, `JobFailure`, `refusal_summary`), `:444-495` (`export_documents`), `:706-750` (`print_job`), `:828-905` (`field_values`), `crates/mw-core/src/document_templates.rs:34-56` (`PrintWarnings`), `crates/mw-core/src/orders/devices.rs:87` (`reference`), `crates/mw-docs/src/typst_gen/blocks.rs:97-101, 287`.

**Что не так.**
- Ошибка своего Typst-кода может содержать значение поля, например имя клиента. В журнал программы идёт безопасная сводка, а в архив диагностики сервера — полный текст.
- После одной разовой задержки рендерера редактор шаблона до перезапуска показывает «При печати использован стандартный шаблон», хотя всё уже печатается своим.
- Заказ и его платежи читаются разными запросами. Если в этот миг заказ выдали с оплатой, в акте «Оплачено» уже новое, а даты выдачи нет.
- Пачка из 100 заказов собирает данные по одному, около семи запросов на заказ.
- Штрихкод с растяжением на весь лист при печати «1 экземпляр» получает обычную высоту.

**Решение.**
- Выделить из `refusal_summary` функцию `docs_error_summary(&DocsError) -> String`. В `docs_error` и `print_job` передавать в `render_failure` только сводку.
- `PrintWarnings` хранит `(version, reason, transient)`. Новый `JobFailure::is_transient`: `NoCodeRenderer`, `CodeTimeout`, `WorkerCrashed`, `WorkerUnavailable`. `clear_transient(kind, version)` удаляет запись, если версия совпала и отказ был разовым; вызывать после успешной печати своего шаблона с кодом. Ошибки самого кода не снимать: другой заказ мог просто не задеть её.
- Общая `order_documents(&self, actor, kind, ids: &[i64]) -> Result<Vec<DocumentData>, CoreError>` для одного заказа и пачки. Внутри одного `read_snapshot` — по одному запросу на набор: заказы, связи и устройства (новая `references(conn, ids)` рядом с `reference`), клиенты, телефоны, точки, `payment_sums_by_order`. Снимок закрыть до рендера. Логотип и настройки читать вне снимка.
- Порядок документов, отказ для выкупа и `NotFound` с номером первого отсутствующего заказа прежние. Состав и значения полей — те же, что у `field_values` на момент работы.
- Растяжение штрихкода: один признак в `Generator` — `template.layout == OnePerPage && opts.layout(template) == OnePerPage`. Использовать в `barcodes` и в ветке `BlockBody::Barcode` вместо роли экземпляра. Условие на исходную раскладку нужно, чтобы двойной акт, напечатанный одним экземпляром, не получил внезапно штрихкод на весь лист. `CopyRole::Client` оставить для фильтра блоков.

- [x] Тест `code_refusal_support_detail_has_no_field_values` в `crates/mw-api/tests/document_templates.rs` по образцу `fallback_without_renderer_has_private_support_detail`: блок `#panic(v("client.name"))`, в диагностике нет имени клиента, есть «ошибок в своём коде: 1». Исправление. Коммит: `Не записывать значения полей документа в диагностику`
- [x] Тест `transient_print_warning_clears_after_success` в `document_templates.rs`: разовая запись версии 3 снимается вызовом для версии 3, не снимается для версии 2, постоянная остаётся. Исправление. Коммит: `Снимать предупреждение о шаблоне после успешной печати`
- [x] Замер: `export_documents` на 100 заказов через `logged_core`, записать число запросов (ожидается около 700). Порог: больше 20. Тест `batch_documents_use_bounded_queries` в `crates/mw-core/tests/documents.rs`: не больше 20. Гонку чтения тестом не воспроизвести, её закрывает общий снимок; существующие `document_fields_exact_*` проходят без изменений. Если порог не достигнут, снимок для одного заказа всё равно сделать.
- [x] Исправление. Коммит: `Собирать данные документов из одного снимка`
- [x] Тест `intake_client_copy_keeps_barcode_fill` в `crates/mw-docs/src/layout_tests.rs`: раскладка «один на лист», `fill = true`; без выбора экземпляров и с `Client` высота изображения одинакова и больше `height_mm`; с `Both` высота `barcode.svg` соответствует `height_mm`. Исправление. Коммит: `Растягивать штрихкод при печати одного экземпляра акта`
- [x] Проверки: `cargo test -p mw-docs`, `cargo test -p mw-core --lib document`, `cargo test -p mw-core --test documents --test document_templates`, `cargo test -p mw-api --test document_templates --test documents`.

**Готово, когда** диагностика не содержит данных заказа, предупреждение соответствует последней печати, а пачка документов читает базу постоянным числом запросов.

### 11.9. Вход со старым паролем и срок простоя

**Важность:** мелкая · **Зависит от:** 6.6 · **Находки:** core-auth-infra-01, core-auth-infra-02, x-money-time-04

**Где:** `crates/mw-core/src/auth/sessions.rs:82-221` (`login_with_check`, `commit_login`, `mobile_owner`, `insert_session`), `:275-316` (`authenticate`), `:395` (тест `login_commit_rejects_user_changed_after_verification`).

**Что не так.**
- Сотрудник из базы MyWork 2 впервые входит сразу с компьютера и телефона. Первый запрос обновляет хэш пароля, второй видит изменённый хэш и отвечает «неверный логин или пароль». В журнале появляется ложный отказ, одна из пяти попыток списана.
- Отметки сеанса хранятся и сравниваются в местном времени предприятия. После смены пояса на западный отметка активности часами не обновляется, срок простоя сдвигается.

**Решение.**
- `commit_login` возвращает `CommitOutcome { Session(Session), Stale, Upgraded(user::Model) }`. Если обновление хэша затронуло 0 строк, перечитать пользователя в той же транзакции. Он может войти и схема уже `argon2` — это `Upgraded`, иначе `Stale`.
- При `Upgraded` `login_with_check` один раз проверяет пароль по свежему хэшу через `hash_gate.run` (без повторного `on_check`) и вызывает `commit_login(fresh, None, …)`. Любой другой исход — обычный отказ с записью в журнал. Argon2 внутри транзакции записи не выполнять.
- Отметки `created_at` и `last_seen_at` писать и сравнивать в `self.now_utc().naive_utc()` в `insert_session`, `authenticate` (вместе с `touch_session` из 6.6) и `mobile_owner`. Время записи журнала `user.login` остаётся `self.now()`.
- Миграция не нужна. Старая отметка отличается от UTC на пояс предприятия: к востоку от Гринвича она «из будущего», к западу — старше настоящей. Первый запрос перепишет её, если обновлять при `(now - last_seen_at).abs() > LAST_SEEN_THROTTLE_SECS`.
- Граница перехода: сеанс, которым пользовались в последние 29 суток, не закроется ни в одном поясе. У простаивающего сеанса срок в 30 дней один раз сдвинется не больше чем на пояс: к западу закроется раньше, к востоку — позже, самое большее на 14 часов. Отличить старую отметку от новой без миграции нельзя, этот сдвиг принят.

**Не менять:** `SESSION_IDLE_DAYS`, `LAST_SEEN_THROTTLE_SECS`, ограничитель попыток в `mw-api`.

- [x] Тесты в `crates/mw-core/tests/sessions.rs` через `cores()`:
  - `concurrent_first_login_with_legacy_password_succeeds`: два входа через `tokio::join!` успешны, записей `user.login_failed` нет, схема `argon2`, сеансов два. Неверный пароль по-прежнему отклоняется;
  - `session_activity_ignores_timezone_change`: вход, пояс на 7 часов западнее, часы вперёд на 2 минуты — `authenticate` обновил отметку. Сеанс истекает через 30 суток после неё, а не на 7 часов позже. Отметка из будущего исправляется первым запросом;
  - `local_session_marks_survive_the_switch_to_utc`: отметки в местном времени записаны прямо в базу, пояса `Asia/Kamchatka` и `Pacific/Honolulu`. Сеанс, которым пользовались час назад, принят, отметка стала равна текущему времени UTC. Сеанс без обращений 31 сутки отклонён.
- [x] Исправление. В `login_commit_rejects_user_changed_after_verification` ожидать `Upgraded` для пользователя со сменённым паролем и `Stale` для отключённого.
- [x] Проверки: `cargo test -p mw-core --lib auth`, `cargo test -p mw-core --test sessions --test mobile --test users`, `cargo test -p mw-api --test auth`.
- [x] Коммит: `Принимать одновременный первый вход и считать простой сеанса по UTC`

**Готово, когда** оба одновременных входа с верным паролем проходят, а смена пояса не влияет на срок сеанса.

### 11.10. Права на смежные действия

**Важность:** мелкая · **Зависит от:** — · **Находки:** core-clients-01, core-stock-a-03, x-authz-matrix-02, x-dup-rust-03

**Где:** `crates/mw-core/src/dictionaries.rs:411-556` (`rename_dictionary_item_everywhere`, `merge_dictionary_items`), `crates/mw-core/src/stock/items.rs:534-553` (`update_stock_item`), `crates/mw-core/src/stock/balances.rs:415-528` (`save_stock_balance`, `transfer_stock`), `crates/mw-core/src/backups/mod.rs:487-530` (`update_backup_settings`), `crates/mw-core/src/stock/entry.rs:63-82` (`current_actor`), `crates/mw-core/src/cash/write.rs:334`, `crates/mw-core/src/stock/operations/mod.rs:191`, `crates/mw-core/src/auth/roles.rs:151`, `crates/mw-core/src/auth/users.rs`, `crates/mw-core/src/auth/users/merge.rs:76`.

**Что не так.**
- Замена «Типа запчасти» из справочника меняет позиции склада по одному `settings_manage`. Замена бренда или цвета на складе требует ещё `stock_view` и `stock_edit`.
- Правка позиции, остатка и перемещение требуют только `stock_edit`, но возвращают полную карточку с ценой и остатками. Новые команды склада требуют и `stock_view`.
- Удалить копию можно только с `settings_manage` и `users_manage`. Но уменьшить «Хранить» с 10 до 1 можно с одним `settings_manage`, и следующая автокопия удалит девять прежних.
- Запись ждёт очереди, а права проверены до ожидания. Если за это время право `cash_manage` сняли, расход всё равно запишется. Добавление позиции склада в той же ситуации отказывает.

**Решение.**
- При `in_orders = true` и `DictionaryKind::PartType` обе функции справочника требуют `StockView`, затем `StockEdit`. Вид значения известен только после `load_item`, поэтому проверка стоит сразу за ним, до первой записи. На странице `apps/ui/src/routes/(app)/settings/dictionaries/+page.svelte` без этих прав не предлагать замену в позициях: `where = ''` для `RenameEverywhereDialog`, `null` для `MergeDialog`, приведение написания (`renameEverywhere(…, true)`) недоступно. Дополнить описания маршрутов в `crates/mw-api/src/routes/catalogs.rs`.
- `update_stock_item`, `save_stock_balance`, `transfer_stock` после `StockEdit` требуют `StockView`, как `assign_stock_point`.
- `create_stock_item` не менять: `crates/mw-core/tests/stock_entry.rs:275` намеренно закрепляет, что ему достаточно `stock_create`.
- `update_backup_settings`: если `keep` меньше текущего, дополнительно `UsersManage`. Остальные поля и увеличение — как сейчас. На `apps/ui/src/routes/(app)/settings/backups/+page.svelte` поле «Хранить» недоступно без `mayChange`. Обновить заголовок и описание в `crates/mw-api/src/routes/backups.rs`.
- Перенести `current_actor` в `crates/mw-core/src/auth/sessions.rs` и добавить `Core::begin_write_as(&self, actor: &Actor) -> Result<(DatabaseTransaction, Actor), CoreError>`. Сотрудник без `user_id` возвращается без изменений.
- Перевести на неё три нынешних вызова `current_actor`, `post_cash`, `post_stock_operation`, `update_role`, `update_user`, `set_password`, `merge_users`. Сразу после получения транзакции, до поиска прежнего `request_key`, повторить ту же проверку прав и дальше использовать только нового `Actor`. Быстрый отказ до ожидания оставить.

**Решение владельца:** требовать ли права склада для замены «Типа запчасти» в позициях? По умолчанию: да, как для бренда и цвета. Заказы и клиенты по-прежнему меняются по одному `settings_manage`.

**Решение владельца:** требовать ли `users_manage` для уменьшения «Хранить»? По умолчанию: да, потому что это удаляет копии.

**Не менять:** остальные команды записи. Перевод всех на `begin_write_as` в эту задачу не входит.

- [x] Тесты через `cores()`: `part_type_rewrite_requires_stock_rights` в `crates/mw-core/tests/dictionary_rewrite.rs` (переименование и объединение: без прав склада — `Forbidden(StockView)`, с одним просмотром — `Forbidden(StockEdit)`, позиция не изменилась, с `in_orders = false` проходит); `stock_writes_need_stock_view` в `crates/mw-core/tests/stock_balances.rs` (пустая правка, остаток, перемещение с `from == to`); `reducing_keep_needs_users_manage` в `crates/mw-core/tests/backups.rs` (10 → 1 отказ и прежнее значение, 10 → 20 проходит, с обоими правами проходит); `revoked_cash_permission_is_rechecked_under_the_write_lock` в `crates/mw-core/tests/cash.rs` по образцу `crates/mw-core/tests/stock_entry.rs:245`.
- [x] Исправление. В тесте `compatibility_is_versioned_audited_and_preserved_on_restore` (`crates/mw-core/tests/stock_compatibility.rs:118`) дать `editor` ещё `StockView`.
- [x] Интерфейс и случаи без прав в `apps/ui/src/lib/settings/dictionaries-page.test.ts` и `apps/ui/src/lib/settings/backups-page.test.ts`.
- [x] Контракт: `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`.
- [x] Проверки: `cargo test -p mw-core --test dictionary_rewrite --test stock --test stock_balances --test stock_compatibility --test stock_entry --test stock_catalog --test stock_load_apply --test stock_operations --test backups --test cash --test users --test users_merge`, `cargo test -p mw-api --test stock --test stock_balances --test users --test backups`; из `apps/ui` — `npx vitest run src/lib/settings`.
- [x] Коммит: `Проверять права смежных действий и перечитывать их перед записью`

**Готово, когда** одинаковые по последствиям действия требуют одинаковых прав, а снятое право действует и на уже ожидающую запись.

### 11.11. Одинаковый порядок в SQLite и PostgreSQL

**Важность:** мелкая · **Зависит от:** — · **Находки:** core-orders-a-03, core-orders-b-05

**Где:** `crates/mw-core/src/orders/summary.rs:155-162` (`Core::order_values`), `crates/mw-core/src/orders/devices/read.rs:298-306` (`load_rows`), `crates/mw-core/src/sql.rs:10` (`text_sort`).

**Что не так.** Подсказки значений берут первые 20 по частоте, при равенстве — по тексту. В PostgreSQL порядок текста зависит от локали базы, поэтому после переноса на сервер та же мастерская видит другие подсказки. Рядом, в истории устройства, правильное правило записано вручную строкой SQL с зашитыми именами таблицы и столбца.

**Решение.**
- В `order_values` сортировать ключ через `crate::sql::text_sort(backend, Expr::col(key_col))`.
- В `load_rows` заменить ветку с `COLLATE "C"` на `text_sort(db.get_database_backend(), serial_key())`. Поведение то же.

- [x] Тест `order_values_tie_break_is_binary_on_all_backends` в `crates/mw-core/tests/orders_summary.rs` через `cores()`: 25 моделей по одному заказу — кириллица, латиница, «a-1» и «a1». Запрос с пустой строкой возвращает первые 20 ключей в двоичном порядке. Сейчас может падать только на PostgreSQL с локалью, отличной от `C`. Если локаль тестовой базы `C`, запиши это в журнал.
- [x] Исправление обоих мест. Для истории устройства нового теста не нужно: порядок сверяет `crates/mw-core/tests/transfer.rs`.
- [x] Проверки: `cargo test -p mw-core --test orders_summary --test devices --test transfer` с `MW_TEST_PG_URL`.
- [x] Коммит: `Сортировать подсказки одинаково в SQLite и PostgreSQL`

**Готово, когда** одна и та же база даёт одинаковые подсказки на обеих СУБД.

### 11.12. Смена вида статуса

**Важность:** мелкая · **Зависит от:** 11.1 (помощники замера) · **Находки:** x-dup-rust-01, core-orders-b-03

**Где:** `crates/mw-core/src/statuses.rs:262-290` (`Core::update_status`), `crates/mw-core/src/orders/payments.rs:341-362` (`restage_payments_for_status`).

**Что не так.**
- Смена вида статуса между «выдан» и остальными меняет расчёт всех его заказов, но другие рабочие места не получают сигнал. Они показывают прежний расчёт до следующего события.
- Этапы платежей переводятся по одному заказу, по три запроса. У статуса с 30 000 выданных заказов это около 90 000 запросов под общей блокировкой записи.

**Решение.**
- Запомнить `kind != current.kind` до `current.into()` и после `commit` вызвать `self.order_updates.send_replace(())`. Для имени, цвета и архива сигнал не нужен.
- `restage_payments_for_status` — два запроса без цикла, в таком порядке. Первый: `orders.prepayment` = сумма всех платежей заказа, для заказов статуса, у которых есть платёж не на этапе `before_issue`. Второй: перевести эти платежи на `before_issue`. После перевода на этом этапе будут все платежи, поэтому сумма верна. `SUM` привести: `CAST(COALESCE(SUM(amount), 0) AS BIGINT)`. Подзапросы собирать через `sea_query`.
- Удалённые заказы обрабатываются, версии заказов не меняются, как сейчас.

**Не менять:** `restage_payments` для одного заказа.

- [x] Тест `changing_status_kind_notifies_order_lists` в `crates/mw-core/tests/catalogs.rs`: после смены вида `ready` → `issued` подписка `subscribe_order_updates` видит изменение, после повтора той же правки — нет.
- [x] Замер в `crates/mw-core/tests/order_payments.rs`: 100 выданных заказов с платежом `at_issue`, смена вида. Записать число запросов (ожидается больше 300). Порог: больше 50. Тест `status_kind_change_restages_payments_in_bounded_queries` — не больше 50.
- [x] Расширить `changing_an_issued_status_kind_restages_its_orders_including_deleted`: несколько заказов с платежами `at_issue` и `after_issue`; все платежи на `before_issue`, `prepayment` равен их сумме; заказ без таких платежей не изменился.
- [x] Исправление.
- [x] Проверки: `cargo test -p mw-core --test catalogs --test order_payments --test order_settlements`.
- [x] Коммит: `Сообщать о смене вида статуса и переводить платежи одним запросом`

**Готово, когда** другие рабочие места обновляются сразу, а число запросов не зависит от числа заказов статуса.

### 11.13. Чек-листы на сервере

**Важность:** мелкая · **Зависит от:** — · **Находки:** core-misc-01, core-misc-02

**Где:** `crates/mw-core/src/checklists.rs:193-201, 349-358, 416-434` (`ChecklistStamp`, `snapshot`, `mark_previous_intake`), `:492-533` (`checklist_template_usage`), `crates/mw-core/src/orders/update.rs:1452-1467`, `apps/ui/src/lib/checklists/inspection.ts:275-276`.

**Что не так.**
- Отметку `previous_intake` ставит только код под тестовой фичей `testing`. В рабочей программе она всегда `false`. Ветка интерфейса и тест проверяют то, чего у пользователя не бывает.
- При открытии мастера чек-листа сервер читает полные чек-листы всех заказов модели, чтобы посчитать частоту шаблонов. Чек-листы появились недавно, сейчас это незаметно.

**Решение.**
- Удалить поле `previous_intake` целиком: `mark_previous_intake`, блок `StatusIntent::Warranty` в `change_status_in`, поле в `ChecklistStamp` и `snapshot`, ветку в `olderThanIntake`, проверки в `inspection.test.ts`, `ChecklistButton.test.ts`, `apps/ui/e2e/checklists.spec.ts:84` и тест `backdated_warranty_keeps_both_checks_in_the_previous_intake`. Сохранённые чек-листы с этим полем продолжат читаться: у `ChecklistStamp` нет `deny_unknown_fields`. У прежней версии программы поле с `serde(default)`, откат тоже безопасен.
- `accept_legacy_warranty_case` и сам `StatusIntent::Warranty` оставить: на них держатся другие тесты.
- Частота шаблонов, если замер подтвердит: считать по последним 500 приёмам модели — `ORDER BY received_at DESC, id DESC LIMIT 500`. Новую колонку и миграцию данных не вводить.

**Решение владельца:** допустимо ли считать частоту по последним 500 приёмам модели, а не по всем? По умолчанию: да, порядок подсказок от этого становится только свежее. Вопрос возникает, только если замер подтвердит проблему.

- [x] Удалить поле. Новый тест не нужен, поведения не было. Контракт: `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`.
- [x] Замер: полностью заполненный чек-лист на 48 пунктов, длина `orders.checklist` × 1 000 заказов одной модели. Порог: больше 5 МБ на одно открытие мастера. Меньше — закрыть часть записью в журнале.
- [x] Если порог превышен: в тест частоты (`crates/mw-core/tests/checklists.rs:70`) добавить 501 приём — учтены последние 500, удалённый заказ, пустой чек-лист и другая модель не считаются. Затем правка.
- [x] Проверки: `cargo test -p mw-core --lib checklists`, `cargo test -p mw-core --test checklists --test orders_history --test order_payments --test reports_handoffs --test order_dates`; из `apps/ui` — `npx vitest run src/lib/checklists`, `npm run check`.
- [x] Коммит: `Убрать недостижимую отметку прежнего приёма из чек-листов`

**Готово, когда** `rg previous_intake` по `crates` и `apps/ui` ничего не находит, а решение о частоте шаблонов записано с числами.

### 11.14. Разбор параметров запросов

**Важность:** мелкая · **Зависит от:** — · **Находки:** x-sec-web-05, api-routes-b-01, x-api-contract-03, core-cash-01

**Где:** `crates/mw-api/src/public_status.rs:10-14` (`page`), `crates/mw-api/src/error.rs:228-241, 356-378` (`ApiError::rejection`), `crates/mw-api/src/routes/stock_catalog.rs:16-29` (`stock_input`), `crates/mw-api/src/routes/stock_load.rs`, `crates/mw-core/src/cash/write.rs:58-68, 212-236` (`point`, `Transfer`), `crates/mw-core/src/cash/shifts.rs:92`, `crates/mw-core/src/cash/payments.rs:49`, `docs/development/backend.md`.

**Что не так.**
- Соцсеть добавила к ссылке статуса `&fbclid=…` — клиент видит «Ссылка недоступна». Ключом считается весь остаток строки после `key=`.
- Ошибка разбора JSON цитирует значение поля, например имя клиента. Текст попадает в ответ и в журнал поддержки. Значения скрыты только на маршрутах справочника и загрузки склада.
- Перемещение денег в архивную точку сообщает об ошибке точки отправления. Сотрудник проверяет не тот список.
- Строка поиска в списках называется то `query`, то `q`, то `search`, а правило нигде не записано.

**Решение.**
- Страница статуса: первая часть вида `key=…` среди разделённых `&`. Раскодировать не нужно, ключ шестнадцатеричный. Проверка длины и знаков остаётся в `public_order_status`.
- Очистку перенести в `ApiError::rejection`, `stock_input` удалить, маршруты склада вернуть к обычным `Json`, `Path`, `Query`. Тексты 413, 415 и общий «Некорректный запрос. Проверьте параметры и формат данных» взять из `stock_input`.
- Исключение — отказы «unknown field» и «unknown variant»: интерфейс узнаёт по ним старый сервер (`apps/ui/src/lib/api/order-query.ts`, `apps/ui/src/lib/stock/StockAddDialog.svelte`). Текст с прежним началом «Некорректный запрос: » сохранять, если перед этими словами нет кавычек и обратных апострофов, а имя подходит под `[a-z][a-z0-9_]{0,39}`. Иначе — общий текст. Так имя вида `PRIVATE-MARKER` из `stock_load_logging.rs` и значение внутри «invalid type» не проходят.
- `write::point(tx, id, field: &'static str)`. Для точки назначения — `target_point_id` и «Выберите действующую точку назначения», для остальных вызовов — `point_id` и прежний текст. Замену ошибки в `payments.rs` оставить.
- Имена параметров не менять. В раздел «Типы и маршруты API» файла `backend.md` записать: в новых списках строка поиска — `query`, страница — необязательные `limit` и `offset` в строке GET-запроса; `q` и `search` в устройствах, подсказках клиентов и кассе сохранены для совместимости.

- [x] Тесты:
  - `status_page_ignores_extra_query_params` в `crates/mw-api/tests/public_status.rs`: `?key=<ключ>&fbclid=x` и `?utm=1&key=<ключ>` дают 200 с названием статуса;
  - в `crates/mw-api/tests/stock_load_logging.rs` добавить к списку запросов `POST /api/v1/orders` и `PATCH /api/v1/clients/{id}` с `PRIVATE-MARKER` в поле неверного типа: 400 `bad_request` без маркера в ответе, журнале и диагностике;
  - в `crates/mw-api/src/extract.rs`: неизвестное поле `zzz` названо в сообщении; `["PRIVATE-MARKER"]` в строковом поле и строка, содержащая «unknown field», не цитируются. В `rejections_become_json_bad_requests` ожидать новый общий текст;
  - `transfer_to_archived_target_point_reports_target_field` в `crates/mw-core/tests/cash.rs`: архивная точка назначения — поле `target_point_id`, архивная точка отправления — `point_id`.
- [x] Исправление и запись правила в документацию.
- [x] Проверки: `cargo test -p mw-api --lib`, `cargo test -p mw-api --test public_status --test stock_load_logging --test stock_load --test stock_catalog --test errors --test logging`, `cargo test -p mw-core --test cash`; из `apps/ui` — `npx vitest run src/lib/api/order-query.test.ts src/lib/stock/StockAddDialog.test.ts`.
- [x] Коммит: `Не цитировать данные в ошибках запросов и точнее разбирать параметры`

**Готово, когда** ссылка статуса работает с лишними параметрами, отказ разбора не содержит введённых значений, а ошибка перемещения указывает на нужную точку.

### 11.15. Ограничения контейнера сервера

**Важность:** мелкая · **Зависит от:** — · **Находки:** server-deploy-03

**Где:** `deploy/compose.yaml:18-35`, `deploy/vps/compose.yaml:42-61`, `deploy/vps/proxy.compose.yaml:9-18` (образец), `deploy/tests/config.sh`, `deploy/tests/compose.sh:41`, `deploy/tests/vps.py:3313`.

**Что не так.** Контейнер сервера принимает файлы из сети, но работает с возможностями Docker по умолчанию. У прокси и у службы systemd лишние права уже убраны. Процесс запущен не от root, поэтому это дополнительная защита, а не открытая дыра.

**Решение.** В обоих файлах для `services.server` добавить `security_opt: ["no-new-privileges:true"]` и `cap_drop: [ALL]`. Порт 8080 и запись в том этого не требуют. `deploy/tests/compose.sh:41` меняет владельца тома в этом же сервисе от root: добавить в эту команду `--cap-add CHOWN`, иначе проверка остановится на ней.

**Не менять:** `read_only` не добавлять. Импорт ZIP из стандартного ввода пишет до 8 ГиБ во временный файл в `/tmp`, с корнем только для чтения он сломается. Сервис `db` не трогать: образ PostgreSQL меняет владельца файлов при запуске.

- [x] Проверка в `deploy/tests/config.sh`: у `app` значение `cap_drop` равно `["ALL"]`, в `security_opt` есть `no-new-privileges:true`. В `deploy/tests/vps.py` такой же тест `test_server_compose_drops_privileges` для `compose.yaml` по образцу `test_proxy_compose_has_no_privileges_or_database_mounts`. До правки обе падают.
- [x] Исправление.
- [x] Проверки: `sh deploy/tests/config.sh`, `python3 deploy/tests/vps.py`, `sh deploy/tests/compose.sh` (запуск, копия PostgreSQL, восстановление и импорт). Если Docker недоступен, запиши `compose.sh` в журнал как непроверенный.
- [x] Коммит: `Убрать лишние права контейнера сервера`

**Готово, когда** оба файла запускают сервер без дополнительных возможностей, а копия, восстановление и импорт работают.

## Завершение этапа

- [ ] Проверки этапа целиком с `MW_TEST_PG_URL`, из корня: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo check --workspace && cargo test --workspace`
- [ ] Та же последовательность из `apps/desktop/src-tauri`: сервер и ядро входят в настольную программу
- [ ] Из `apps/ui`: `npm run verify && npm run test:e2e` на свежих сборках сервера и интерфейса (списки, касса, склад, чек-листы)
- [x] `sh deploy/tests/config.sh`, `python3 deploy/tests/vps.py`, `sh deploy/tests/compose.sh`
- [x] Итог этапа записан в журнал: числа замеров «до» и «после», какие части закрыты без правки, какие решения владельца приняты по умолчанию, что проверено и что осталось непроверенным
