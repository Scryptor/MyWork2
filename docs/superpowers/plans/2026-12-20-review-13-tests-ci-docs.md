# Этап 13. Покрытие тестами, CI и документация

> Мастерская этих правок почти не увидит: они не дают вернуться уже исправленным ошибкам, предупреждают об уязвимых зависимостях и приводят инструкции к выпущенной 0.2.6. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- В 13.1–13.2 рабочий код не меняется: добавляются тесты на уже верное поведение, они проходят сразу. Чтобы убедиться, что новый тест что-то доказывает, временно убрать проверяемую строку (например, `actor.require(…)`), увидеть падение и вернуть её. Если тест падает на нетронутом коде, это отдельная ошибка: записать её в журнал и исправить в той же задаче.
- Этап идёт последним, строки и подписи могли сдвинуться после этапов 2–12. Искать по именам функций и тестов.
- Тесты Rust запускать с `MW_TEST_PG_URL`, иначе PostgreSQL не проверяется.

### 13.1. Отказ в правах проверен на каждой операции

**Важность:** средняя · **Зависит от:** 11.10 · **Находки:** x-tests-rust-01, x-tests-rust-02, x-tests-rust-06, api-routes-b-02

**Где:** ядро — `crates/mw-core/src/stock/balances.rs` (`transfer_stock`, `assign_stock_point`), `crates/mw-core/src/stock/places.rs` (`move_stock`), `crates/mw-core/src/attachments/drafts.rs` (`list_draft_attachments`, `discard_draft`), `crates/mw-core/src/assignments/progress.rs` (`mark_assignment`, `set_assignment_notice`), `crates/mw-core/src/clients.rs` (`find_clients_by_phone`), `crates/mw-core/src/clients_merge.rs` (`similar_clients`); подписка — `crates/mw-api/src/routes/order_events.rs:95` и `stream`.

**Что не так.** Права проверяет только ядро, на маршрутах другой защиты нет.
- Девять операций в тестах вызываются лишь с достаточными правами. Если строку с проверкой случайно удалят, все тесты останутся зелёными.
- Права `assignments_use` и `order_master_assign` не проверены на отказ через HTTP: подмена сотрудника системным актором в обработчике пройдёт незамеченной.
- Десять проверок отказа сведены к `is_err()` и проходят при любой другой ошибке.
- Ни один тест API не проверяет, что событие `stock` получает только сотрудник с `stock_view` и что потеря права закрывает открытую подписку.

**Решение.** Актора брать с соседними правами, но без нужного, и сверять точный вариант `CoreError::Forbidden(Permission::…)`. Для операций записи дополнительно сверить, что данные, версия и `count_audit` не изменились.

| Файл и тест | Что ожидается |
| --- | --- |
| `crates/mw-core/tests/stock_balances.rs`, `transfer_and_assignment_require_stock_edit` | актор со `StockView`: `transfer_stock` и `assign_stock_point` → `StockEdit` |
| `crates/mw-core/tests/stock_places.rs`, рядом с проверками `put_stock` и `unplace_stock` | `move_stock` → `StockEdit` |
| `crates/mw-core/tests/attachments_upload.rs`, `draft_list_and_discard_require_orders_create` | актор с `OrdersEdit`: обе операции → `OrdersCreate`, вложение на месте |
| `crates/mw-core/tests/assignments.rs`, `permission_and_recipient_validation_prevent_partial_creation` | `set_assignment_done`, `set_assignment_step`, `set_assignment_notice` → `AssignmentsUse` |
| `crates/mw-core/tests/clients.rs`, `phone_lookup_and_similar_require_a_client_right` | актор без `ClientsView` и `OrdersCreate` → `ClientsView` (первое право из `require_any`); с любым одним из них — успех |
| `crates/mw-api/tests/assignments.rs`, `board_requires_assignments_use` | сотрудник с `orders_edit` на всех восьми маршрутах получает 403 и `permission = "assignments_use"`; тела запросов корректные, иначе ответит разбор JSON |
| `crates/mw-api/tests/orders.rs`, `assigning_another_master_requires_order_master_assign` | сотрудник с `orders_create` и `orders_edit`: POST и PATCH с чужим `master_user_id` → 403 и `order_master_assign`, версия и мастер прежние |
| `crates/mw-api/tests/order_events.rs`, `stock_events_follow_stock_view_permission` | см. ниже |

Подписка, по образцу соседнего теста, для `apis(Listen::Network)`. Два читателя: `token_with("reader", &[])` и `token_with("viewer", &[StockView])`. После `ready` у обоих администратор создаёт позицию через `POST /api/v1/stock`. `viewer` получает `stock`, `reader` за 500 мс не получает ничего. Затем через `PATCH /api/v1/roles/{id}` у роли «Роль viewer» снимается `stock_view`, создаётся вторая позиция, и `viewer` получает `Message::Close`.

Замена `is_err()` на `matches!(…, Err(CoreError::Forbidden(Permission::…)))`: `save_stock_balance` — `StockEdit`; `order_folder`, `create_order_directory`, `delete_order_file` — `OrdersEdit`; `client_folder_orders` — `ClientsView`; `stock_returns` — `StockView`; `create_order` — `OrdersCreate`; `post_cash` с `open_shift` — `Cash`; `stock_distribution` и `distribute_stock` — `StockEdit`. Места — в `stock_balances.rs`, `order_folders.rs`, `cash.rs`, `stock_operations.rs`, `orders_create.rs`, `stock_distribution.rs` той же папки `crates/mw-core/tests`. Другие `is_err()` в этих файлах не трогать.

- [x] Тесты ядра из таблицы и точные варианты отказа вместо `is_err()`.
- [x] Тесты API: поручения, мастер, подписка.
- [x] Проверки: `cargo test -p mw-core --test stock_balances --test stock_places --test attachments_upload --test assignments --test clients --test order_folders --test cash --test stock_operations --test orders_create --test stock_distribution`, `cargo test -p mw-api --test assignments --test orders --test order_events`, `cargo clippy -p mw-core -p mw-api --tests -- -D warnings`.
- [x] Коммит: `Проверить отказ в правах для операций склада, поручений, черновиков и подписки`

**Готово, когда** удаление любой из перечисленных проверок прав роняет хотя бы один тест.

### 13.2. Одновременные записи, пакеты и планы запросов

**Важность:** средняя · **Зависит от:** — · **Находки:** x-tests-rust-03, x-tests-rust-04, x-tests-rust-05, x-tests-rust-08

**Где:** `crates/mw-core/tests/sqlite_file_concurrency.rs`, `crates/mw-core/tests/import.rs:895` (`file_sqlite_core`), `crates/mw-core/tests/common/mod.rs`; `crates/mw-core/src/stock/balances.rs` (`assign_stock_point`); `crates/mw-db/src/masters.rs:46` (`LINK_CHUNK`); `crates/mw-core/tests/masters_migration.rs`, `crates/mw-db/tests/status_tokens.rs`; `crates/mw-core/tests/clients.rs:646-676`; `.github/workflows/ci.yml` (задание `postgres`).

**Что не так.**
- Рабочая SQLite — файл в режиме WAL с пулом из пяти соединений, а тесты склада и платежей идут в памяти с одним соединением. Операция, начатая через обычный `db.begin()` вместо `begin_write()`, даст мастерской «database is locked», а тесты пройдут.
- Назначение точки идёт пачками по 100 позиций в одной транзакции, но проверено на двух позициях. Частичная запись при конфликте во второй пачке останется незамеченной.
- Вторая порция связывания мастеров (по 1000 заказов) и постраничных миграций (по 128) не выполняется ни в одном тесте.
- Проверка скорости фильтра «Похожие» на 20 000 клиентов помечена `#[ignore]` и нигде не запускается. Возврат к квадратичному запросу на PostgreSQL никто не заметит.

**Решение.**
- `file_sqlite_core(path: &Path) -> Core` перенести из `import.rs` в `common/mod.rs` и использовать в обоих файлах.
- Заказы для миграций создавать одним `INSERT … WITH RECURSIVE … SELECT`, он работает в обеих СУБД. Даты писать строкой без `CAST`: SQLite превратит её в число.
- В проверке фильтра поднять предел с 1 до 3 секунд одной константой (сейчас число записано дважды) и поправить комментарий. Квадратичный запрос на 20 000 клиентов не уложится и в этот срок, а общей машине CI нужен запас.
- В задание `postgres` добавить шаг после общих тестов: `cargo test --locked -p mw-core --test clients duplicates_filter_is_fast_on_many_clients -- --ignored`. Ту же команду записать в «Базы данных» файла `docs/development/testing.md`.

**Не менять:** выпущенные миграции и код ядра.

- [x] Тест `sqlite_file_concurrency.rs`, `last_unit_on_file_sqlite_goes_to_one_writer` (`multi_thread`, 8 задач `tokio::spawn`, восемь заказов, одна деталь): успешна ровно одна, остальные получают `Validation [("quantity", "not_enough_stock")]`, остаток 0, одна строка `order_parts`, одна запись `order.part_added`.
- [x] Тест там же, `payment_retries_on_file_sqlite_write_once`: 8 одновременных `add_order_payment` с одним `request_key` и одним сотрудником дают одну строку `order_payments`, ни одна задача не получает ошибку БД.
- [x] Тест `stock_balances.rs`, `assignment_over_one_batch_is_atomic`: 101 позиция без точки с остатком 1. С устаревшей версией последней — `Conflict`, остатки и версии прежние, записей `stock.transferred` нет. С верными версиями — 101 запись и весь остаток на точке.
- [x] Тест там же, `assignment_list_limits`: пустой список, 501 номер и повтор номера дают `Validation [("items", "invalid")]`.
- [x] Тест `masters_migration.rs`, `more_than_a_thousand_orders_of_one_master_are_linked`: база до `BEFORE_MASTERS`, 1001 заказ одного мастера, после `migrate` у всех один и тот же непустой `master_user_id`.
- [x] Тест `status_tokens.rs`, `tokens_cover_every_page`: `all_backends_up_to(31)`, 257 заказов, после `migrate` все `status_token` заполнены и различны.
- [x] Шаг CI, команда в `testing.md`, предел 3 секунды. В `apps/desktop/scripts/release-workflows.test.mjs` — тест «PostgreSQL проверяет скорость фильтра „Похожие“».
- [x] Проверки: `cargo test -p mw-core --test sqlite_file_concurrency --test stock_balances --test masters_migration --test import`, `cargo test -p mw-db --test status_tokens`, сама проверка с `--ignored` на обеих СУБД, `node --test scripts/release-workflows.test.mjs` из `apps/desktop`.
- [x] Коммит: `Проверить одновременные записи, вторую пачку и скорость поиска похожих клиентов`

**Готово, когда** новые тесты проходят на SQLite и PostgreSQL, а задание `postgres` выполняет проверку фильтра.

### 13.3. Пробелы в тестах интерфейса

**Важность:** средняя · **Зависит от:** 1.1, 1.2, 5.8, 9.11, 11.14, 12.13 · **Находки:** x-tests-ui-05, x-tests-ui-06, x-tests-ui-08, x-tests-ui-09, x-tests-ui-10

**Где:** `apps/ui/src/lib/cash/OperationDialog.svelte`; `apps/ui/e2e/backups.spec.ts`, `apps/ui/e2e/support/server.mjs`, `apps/ui/e2e/support/fresh.ts`; ожидания в `intake.spec.ts`, `clients.spec.ts`, `login.spec.ts`, `order-panel.spec.ts`; `apps/ui/src/lib/design/no-raw-colors.test.ts`, `no-width-media.test.ts`; `apps/ui/src/lib/reports/OrdersReport.svelte:189-208` (`metric`), `apps/ui/e2e/reports.spec.ts:171-185`, `orders.spec.ts:59-62`, `issue-required.spec.ts:162`.

**Что не так.**
- Окно денежных операций не имеет теста компонента. Если после отказа сервера пропадёт повторное чтение остатка, кассир будет получать один и тот же отказ.
- Сквозной тест копий только назначает восстановление и отменяет его. Возврат данных через интерфейс и перезапуск не проверен.
- Тест приёма ждёт 7 секунд, чтобы убедиться в отсутствии запроса. Если срок «Отменить» станет длиннее, он пройдёт впустую.
- Проверка цветов не видит `.ts`, `oklch(…)` и `background: white`, проверка ширины — `innerWidth` и переименованный импорт `MediaQuery`. Строка `'image/*'` в коде скрывает от проверок следующий за ней текст.
- Суммы отчёта, счётчики фильтров и ошибка гарантии ищутся по классам и id.

**Решение.**

*Касса.* `OperationDialog.test.ts` рядом с компонентом (файл уже создан в 4.16 и дополнен в 9.11, добавить случаи в него), моки `#lib/api/cash.js`, `#lib/api/catalogs.js` и `#lib/app/context.svelte.js` по образцу `apps/ui/src/lib/stock/StockPlaces.test.ts`. Компонент не менять.

*Копии.* Выбор программы сервера вынести из `server.mjs` в `apps/ui/e2e/support/server-binary.mjs` (новый): `serverBinary()` учитывает `MW_E2E_SERVER_BIN`, `CARGO_TARGET_DIR` и Windows. `apps/ui/e2e/support/restartable.ts` (новый) экспортирует `startServer(port)` с полями `origin`, `restart()` и `stop()`. Он запускает `mw-server` с теми же параметрами, что `server.mjs`, на своей временной папке, ждёт `/api/v1/server-info`, останавливает закрытием stdin с ожиданием выхода, `stop()` удаляет папку. Порты — `RESTART_PORTS = { chromium: 4210, webkit: 4211 }` в `fresh.ts`. В списки `playwright.config.ts` их не включать: сервер поднимает сам тест.

*Ожидания.* Где проверяется отсутствие отложенного действия — `page.clock.install()` до открытия страницы, `fastForward(30_000)` и короткое `waitForTimeout(300)`, как в `order-photos.spec.ts:246-258`. Это `intake.spec.ts:1157`, `clients.spec.ts:299` и `:499`, `login.spec.ts:297` и `:411`. Если в двух сценариях входа подменённые часы мешают переподключению, оставить там прежнее ожидание и записать причину в журнал. В `order-panel.spec.ts`: строка 443 — ждать отправки первого PATCH (`page.waitForRequest`), 446 — отправки второго (очередь шлёт его только после обработки первого ответа), 470 и 481 — появления «✓ Сохранено». Остальные вызовы `waitForTimeout` оставить.

*Проверки исходников.* Общий файл `apps/ui/src/lib/design/source-scan.test-helper.ts` (новый): `stripComments(src)` не считает комментарием `/*` внутри строк, `rawColors(path, src)`, `windowWidthReads(path, src)`. Функции цвета — `rgb`, `hsl`, `oklch`, `oklab`, `lab`, `lch`, `hwb` и `color(` с именем пространства; `color-mix()` от переменных разрешён. В `.ts` (без `*.test.ts` и `*.test-helper.ts`) искать hex и функции. Именованные цвета — только в значениях цветовых свойств внутри `<style>`, `.css` и атрибутов `style`, предварительно убрав `var(…)`: в скриптах `'green'` и `'red'` — названия цветов статусов. `innerWidth` разрешён лишь в `apps/ui/src/lib/design/prefs.svelte.ts`, импорт `MediaQuery` из `svelte/reactivity` запрещён под любым именем.

*Локаторы.* В `metric` обернуть подпись внутри `dt` в `span` с id и связать с ней `dd.value` через `aria-labelledby`. В `reports.spec.ts` искать `getByRole('definition', { name: 'Выручка' })`. Счётчики в `orders.spec.ts` — `toHaveAccessibleName(/^Готов\s*[1-9]\d*$/)` и `/^Выданные\s*\d+$/`. Ошибка гарантии — `toHaveAccessibleDescription(/Заполните перед выдачей/)` у поля.

- [x] Тест `OperationDialog.test.ts`: «после отказа записи остатка окно читает его заново» — `postCash` отклонён `ApiError` 422, `cashBook` вызван второй раз, следующая отправка несёт новый `expected`; «без статей и при сбое их загрузки запись недоступна» — текст ошибки, кнопка выключена, «Повторить» снова вызывает `listDictionary`; «нельзя переместить деньги в ту же точку» — после выбора в «Откуда» точки из «Куда» кнопка «Переместить» выключена, `postCash` не вызван.
- [ ] Тест `backups.spec.ts`, «после перезапуска возвращаются данные из копии»: заказ, копия, второй заказ, запрос восстановления в интерфейсе, `restart()`. Первый заказ есть, второго нет, виден текст «Данные восстановлены из копии от …». Прежний тест переименовать: «копия создаётся, восстановление отменяется, копия удаляется».
- [ ] Ожидания времени. Доказательство для `intake.spec.ts`: если временно не снимать отложенное удаление после приёма, тест падает.
- [ ] Примеры в `no-raw-colors.test.ts` и `no-width-media.test.ts`: `'#e11d48'` в `.ts`, `oklch(…)`, `color: white` в `<style>` и `import { MediaQuery as M }` — нарушения; `color: 'green'` в скрипте и `var(--st-red-bg)` — нет; строка `'image/*'` перед нарушением его не скрывает.
- [ ] Локаторы и `aria-labelledby` в `OrdersReport.svelte`.
- [ ] Проверки из `apps/ui`: `npx vitest run src/lib/cash src/lib/design src/lib/reports`, `npm run check`, `npm run lint`, `npm run build && npx playwright test backups intake clients login order-panel reports orders issue-required`.
- [ ] Коммиты по одному на часть, например `Проверить окно операций кассы при отказе сервера` и `Проверить возврат данных из копии после перезапуска`.

**Готово, когда** перечисленные тесты проходят в Chromium и WebKit, а сценарий приёма больше не ждёт 7 секунд.

### 13.4. Общие помощники и время тестов

**Важность:** мелкая · **Зависит от:** 1.2, 13.2, 13.3 · **Находки:** x-tests-ui-07, x-tests-rust-09, x-tests-rust-10

**Где:** `apps/ui/e2e/*.spec.ts`, `apps/ui/e2e/support/api.ts` (`sessionToken`); `crates/mw-docs/tests/code.rs`, `block_code.rs`, `qr.rs` (`decode_all`); `crates/mw-api/tests/attachments.rs`, `stock.rs` (`png`), `crates/mw-api/tests/common/mod.rs`; `crates/mw-db/src/testing.rs`.

**Что не так.**
- Вход заполняется вручную в двух десятках сквозных файлов, определение Ctrl/⌘ — в восемнадцати, поиск панели заказа написан по-разному. Изменение экрана входа потребует правки их всех.
- `decode_all` повторяется в трёх файлах `mw-docs`, одинаковая `png` — в двух файлах `mw-api`.
- Каждый тест с БД заново применяет всю цепочку миграций. Насколько это замедляет прогон, не измерено.

**Решение.**
- `apps/ui/e2e/support/ui.ts` (новый): `signIn(page: Page, login: string, password: string): Promise<void>` (ждёт `/\/orders/`), `mod(page: Page): Promise<'Meta' | 'Control'>`, `orderPanel(page: Page, id: number): Locator` (имя `^№ <id>(?!\d)`). Перевести совпадающие копии. Функции `signInAs`, которые открывают новый контекст, оставить в файлах и построить на `signIn`. В `settings-users.spec.ts` взять `sessionToken` вместо двух ручных разборов `mw.session`. Не переводить `login.spec.ts`, вход в `import.spec.ts` и пароль устройства в `intake.spec.ts`.
- `crates/mw-docs/tests/common/mod.rs` (новый) с `decode_all`; `png` (RGB 40×30) — в общий модуль `mw-api`. Копии `png` в `logo.rs` и `mobile.rs` не трогать, это другие картинки. Копии между крейтами (`mw-core`, `mw-api`, `mw-legacy`) оставить: они короткие, а перенос затащил бы тестовый код в рабочий крейт.
- Миграции: сначала замер. Если порог превышен, ускорить только SQLite: в `sqlite_memory_steps(None)` один раз на процесс подготовить мигрированный файл и открывать его копию с теми же прагмами и одним соединением. `all_backends_up_to` и PostgreSQL оставить с настоящими миграциями.

- [ ] Замер для x-tests-rust-10: время одного `all_backends()` с PostgreSQL и без него × число вызовов в тестах ÷ число потоков, рядом — длительность `cargo test --workspace`. Если доля миграций меньше 20 %, записать цифры в журнал и больше ничего не менять. Если больше — сделать образец SQLite и тест в `crates/mw-db/tests/testing.rs`: копия проходит `mw_db::transfer::check_schema`, содержит те же начальные строки, изменения одной копии не видны в другой.
- [ ] Помощники сквозных тестов.
- [ ] Помощники `mw-docs` и `mw-api`.
- [ ] Проверки: из `apps/ui` — `npm run check`, `npm run lint`, затронутые сценарии в двух браузерах, `rg -l "getByLabel\('Пароль'\)\.fill" e2e` (остаются `support/ui.ts`, `login.spec.ts`, `import.spec.ts` и намеренно явные входы, например с другим контекстом телефона); `cargo test -p mw-docs --test code --test block_code --test qr`, `cargo test -p mw-api --test attachments --test stock`, `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Коммит: `Собрать повторяющиеся помощники тестов в общие модули`

**Готово, когда** вход и поиск панели описаны в одном файле, а решение о миграциях подтверждено цифрами в журнале.

### 13.5. Сборка Mac проверяет исходники и не подменяет опись

**Важность:** средняя · **Зависит от:** 3.10, 12.15 · **Находки:** build-scripts-01, build-scripts-04

**Где:** `apps/desktop/scripts/release-github.mjs` (`verifyHead`, `macBuildInput`, `localContext`), `mac-release.mjs` (`buildLocally`, `runRelease`), `release-inputs.mjs`, `build-macos.sh`, `verify-macos.sh:77`; `docs/update-release.md:115`, `:125`.

**Что не так.**
- Программа собирается из снимка тега, а упаковщик сервера и проверка комплекта берутся из рабочей папки. Режим `build` не сверяет их с `main`. С незакоммиченной правкой `package-server.py` получится архив, которого нет ни в одном коммите, и `stage` загрузит его в выпуск.
- `verify-macos.sh` при повторном запуске заменяет `mac.sha256`. Инструкция советует запускать его после обрыва и просит не заменять опись, но свидетельство подмены файла пропадает.

**Решение.** Инструменты новее тега разрешены намеренно, поэтому брать их из снимка не нужно.
- `release-inputs.mjs`: чистая `verifyTools({ head, main, status })` — ошибка, если `head !== main` или `status` не пуст.
- `release-github.mjs`: внутренний `trustedHead()` читает `main` через API, `HEAD` и `git status --porcelain --untracked-files=all -- ':(top)apps/desktop/scripts'` (путь от корня при любой текущей папке), вызывает `verifyTools` и возвращает `head`. Им пользуются `macBuildInput` и `localContext`; `macBuildInput` дополнительно вызывает `verifyHead(sha, head)`. Обе функции кладут в результат поле `tools`.
- `build-macos.sh` запоминает `git rev-parse HEAD` рабочей копии там же, где `commit`, до перехода в `$work/source` (там нет git), и записывает в `$work/tools` рядом с `$work/commit`.
- Новая `sameTools(built, head, read = git)` в `release-github.mjs`: `built` — предок `head` или сам `head`, и между ними не менялись `build-macos.sh` и `package-server.py`. `verify-macos.sh` в список не входит: он не влияет на содержимое пакетов, а исправить его и повторить проверку готового комплекта разрешает таблица восстановления. `buildLocally` (новая и повторная сборка) и `runRelease` читают `$work/tools` и вызывают её; в `buildLocally` она передаётся последним аргументом, как `compile`, чтобы тест мог её подменить. Простого равенства коммитов не требовать: иначе любая правка документации в `main` обесценит готовую сборку. Сообщение: «Инструменты сборки изменились. Соберите комплект Mac заново».
- `verify-macos.sh`: суммы писать во временный файл в `$work`. Если `mac.sha256` уже есть — сравнить через `cmp` и при расхождении завершиться ошибкой, не трогая опись; если нет — переименовать временный файл.
- `docs/update-release.md`: в таблице восстановления указать, что проверка сама сверяет прежнюю опись, а после правки `verify-macos.sh` её повторяют на том же комплекте; рядом с допуском более нового `main` — что для сборки нужна чистая актуальная `main`.

- [x] Тесты: `release-inputs.test.mjs`, «сборка Mac требует инструменты из main без локальных правок»; `release-github.test.mjs`, «комплект Mac годится, пока не менялись сборщик и упаковщик» (правка `verify-macos.sh` его не обесценивает); в `release-files.test.mjs` дополнить «быстрая сборка Mac повторно использует готовый комплект…» чужим `$work/tools`; в `release-workflows.test.mjs` — «проверка Mac не заменяет готовую опись» (`cmp` есть, безусловной записи в `"$work/mac.sha256"` нет). Подставной API в `update-release.test.mjs` («клиент от подготовки Mac до дозагрузки…») дополнить новой функцией.
- [x] Исправление: сверка инструментов.
- [x] Исправление: опись и документ выпуска.
- [x] Проверки: из `apps/desktop` — `node --test scripts/*.test.mjs`, `bash -n scripts/build-macos.sh scripts/verify-macos.sh`. Настоящую сборку не запускать, её проверит ближайший выпуск; отметить это в журнале.
- [x] Коммит: `Собирать выпуск Mac только инструментами из main и не заменять опись пакетов`

**Готово, когда** сборка с локальной правкой скриптов останавливается до компиляции, а повторная проверка изменённого пакета сохраняет прежнюю опись.

### 13.6. Версии, лицензии и входные файлы

**Важность:** средняя · **Зависит от:** 12.15 · **Находки:** x-ci-docs-01, x-ci-docs-02, build-scripts-07, x-ci-docs-11

**Где:** `.github/workflows/ci.yml:3-9`, `:50-55`, команды Cargo; `apps/desktop/scripts/update-release.mjs` (`main`); `apps/desktop/src-tauri/src/updates/mod.rs:261`; `apps/ui/scripts/check-licenses.mjs`, `apps/desktop/scripts/check-licenses.mjs`, `deny.toml`; `apps/ui/static/licenses/`; `apps/desktop/scripts/package-server.py:31-46`.

**Что не так.**
- Номер MyWork меняют вручную в десятке файлов. Если в `apps/desktop/src-tauri/Cargo.toml` останется старый, выпуск пройдёт все проверки, а установленная программа будет снова и снова предлагать то же обновление. Cargo в CI без `--locked` молча исправляет устаревший `Cargo.lock`, и ошибка всплывает после создания тега.
- Упаковщик сервера вырезает разделы из `docs/server-deploy.md` по точным заголовкам, но CI считает файл обычной документацией. Переименование раздела сломает выпуск.
- Разрешённые лицензии записаны в трёх местах и уже различаются.
- Перечни сторонних компонентов ведутся вручную. Новая зависимость попадёт в установщик без обязательного уведомления об авторах.

**Решение.**
- `apps/desktop/scripts/versions.mjs` (новый): `versionProblems(root)` возвращает список строк «файл: найдено, ожидалось». Эталон — `[workspace.package]` корневого `Cargo.toml`. Сверяются `apps/desktop/src-tauri/Cargo.toml`, `tauri.conf.json`, `package.json` и обе записи `package-lock.json` в `apps/ui` и `apps/desktop`, все `mw-*` в двух `Cargo.lock`, первая строка `README.txt`, `RUST.txt`, `NPM.txt` и `NOTICES.txt` в `apps/ui/static/licenses/`, наличие `docs/releases/<версия>.md`. `main` в `update-release.mjs` после сверки тега вызывает ту же функцию и останавливается при расхождении. В `verifyChanges` (`release-inputs.mjs`) добавить `versions` к разрешённым после тега инструментам. `env!("CARGO_PKG_VERSION")` в `updates/mod.rs` не менять.
- В заданиях `rust`, `postgres`, `desktop`, `e2e-server` добавить `--locked` к `cargo check`, `clippy`, `test` и `build`.
- `docs/server-deploy.md` поставить последним в обоих списках `paths` (после исключений) и исключить в условии `jq` задания `tested`. Комментарий в начале `ci.yml` и строку про заметки выпуска в `AGENTS.md`, «Объём по изменениям», дополнить: файл входит в серверные архивы, после его правки нужен `node --test scripts/release-workflows.test.mjs` из `apps/desktop`.
- Единый перечень лицензий — нынешний набор настольной проверки (11 имён, включая `Apache-2.0 WITH LLVM-exception`). `apps/ui/scripts/licenses.mjs` (новый) экспортирует `ALLOWED_LICENSES` и `missingPackages(packages, listText)`, оба `check-licenses.mjs` берут их оттуда. В `deny.toml` добавить `MIT-0` и `Unicode-DFS-2016`.
- `missingPackages` получает строки `имя@версия` и возвращает те, которых нет в начале строк перечня. Настольная проверка сверяет с `RUST.txt` дерево по всем шести целям, кроме `mw-*` и `option-ext`. Проверка интерфейса сверяет с `NPM.txt` дерево `dependencies`, кроме `lightningcss*` и записей с `optional: true` в `package-lock.json`: платформенные модули (`@rolldown/binding-…`) на каждой ОС свои, в `NPM.txt` записан вариант для Mac. Лишние строки перечня ошибкой не считать.
- В `docs/development/testing.md`, «Зависимости и лицензии», описать обновление перечней: добавить строку с лицензией и номером текста, сам текст в `NOTICES.txt` (совпадающий — сослаться на имеющийся), убрать прежнюю версию, поправить количества в `README.txt`. Отметить, что пакеты, которые входят только в сервер, проверка не видит.

- [x] Тест `apps/desktop/scripts/versions.test.mjs` (новый): «версии MyWork совпадают во всех файлах»; «находит отставшую версию» — на временной копии по очереди меняются `src-tauri/Cargo.toml` и запись `mw-core` в `src-tauri/Cargo.lock`, ответ называет файл.
- [x] Тест `apps/desktop/scripts/check-licenses.test.mjs`: «deny.toml разрешает те же лицензии, что и проверки npm» (до правки падает) и «перечень компонентов совпадает с зависимостями» — пропущенный пакет и старая версия названы, полный перечень даёт пустой ответ. Такой же пример для `NPM.txt` — в `apps/ui/scripts/check-licenses.test.ts`.
- [x] Тест `release-workflows.test.mjs`: «инструкция сервера запускает CI» — порядок в `paths` и исключение в шаге `check`; «Cargo в CI не меняет файлы блокировки» — все перечисленные команды с `--locked`.
- [x] Исправления: версии; CI и `AGENTS.md`; лицензии и перечни.
- [x] Проверки: из `apps/desktop` — `npm run licenses`, `node --test scripts/*.test.mjs`; из `apps/ui` — `npx vitest run scripts`, `npm run licenses`; из корня — `cargo deny check licenses`.
- [x] Коммит: `Сверять версии, файлы блокировки и перечни лицензий до выпуска`

**Готово, когда** отставший номер, незакоммиченный `Cargo.lock`, переименованный раздел инструкции и недостающая запись о компоненте останавливают CI до создания тега.

### 13.7. Известные уязвимости зависимостей и задание desktop

**Важность:** средняя · **Зависит от:** 3.10, 13.6 · **Находки:** x-ci-docs-04, x-ci-docs-06, x-ci-docs-05

**Где:** `.github/workflows/ci.yml` (`tested`, `desktop`, `rust-cache`); `deny.toml`; `docs/update-release.md`, «Подготовка выпуска»; `docs/superpowers/plans/TODO.md:679`.

**Что не так.**
- Ни один workflow не сверяет зависимости с базами уязвимостей. У настольной программы свой `Cargo.lock` с сетевыми и криптографическими пакетами. Выпуск может уйти с известной дырой.
- Задание `desktop` собирает программу только вместе с dev-зависимостями, а они включают `tauri/test` и `mw-legacy/fixtures`. Код для Windows, которому случайно нужна такая возможность, сломается лишь при сборке установщика после тега.
- Предположительно (не подтверждено): кэш Rust пишется только из `main`, а проверки `main` пропускаются, если коммит уже прошёл CI в ветке. После смены `Cargo.lock` ветки могут подолгу собирать зависимости заново.

**Решение.**
- `.github/workflows/advisories.yml` (новый): раз в неделю и `workflow_dispatch`, `ubuntu-24.04`, `permissions: contents: read`, сторонние действия закреплены по SHA. Команды: `cargo deny check advisories`; `cargo deny --manifest-path apps/desktop/src-tauri/Cargo.toml --config deny.toml check advisories`; в `apps/ui` — `npm ci --ignore-scripts` и `npm audit --omit=dev --audit-level=high`. Отдельный запуск не блокирует несвязанные правки. Один упавший шаг не должен скрывать остальные: `if: ${{ !cancelled() }}`.
- В `deny.toml` раздел `[advisories]` с `unmaintained = "workspace"`: заброшенные пакеты глубоко в дереве Tauri обновить нельзя, а уязвимости проверяются у всех. Если текущие файлы блокировки уже дают записи, сначала обновить пакет в пределах совместимой версии. Не получается — `ignore` с номером и причиной.
- В «Подготовку выпуска» добавить сверку последнего запуска `advisories`, пункт в `TODO.md:679` отметить выполненным.
- В `desktop` после `Format` добавить на обеих ОС `cargo check --workspace --locked`. Ограничение шага в задании `rust` не снимать: настольная программа подключает крейты сервера обычными зависимостями, поэтому их код для Windows проверит этот же шаг, а у `rust` на Windows мало запаса времени.

- [x] x-ci-docs-05, сначала подтвердить: `gh cache list --repo Scryptor/MyWork2` и даты правок обоих `Cargo.lock`, в журнале последнего запуска ветки — полное или частичное совпадение ключа и время сборки зависимостей. Если свежая запись появлялась, записать это в журнал и код не менять. Если нет — в задании `tested` для `refs/heads/main` не пропускать проверки, когда между прежним и новым `main` изменился один из `Cargo.lock` или `rust-toolchain.toml`: этот прогон и обновит кэш.
- [x] Тесты в `release-workflows.test.mjs`: «зависимости проверяются на известные уязвимости» — обе команды `cargo deny` и `npm audit` в `advisories.yml`, есть `schedule`; «настольная программа проверяется без dev-зависимостей» — шаг `cargo check` в `desktop` без `--all-targets` и без условия по ОС. До исправления падают.
- [x] Исправление: `advisories.yml`, `deny.toml`, документы.
- [x] Исправление: шаг в `desktop`.
- [x] Проверки: обе команды `cargo deny` и `npm audit` локально; из `apps/desktop` — `node --test scripts/release-workflows.test.mjs`; из `apps/desktop/src-tauri` — `cargo check --workspace --locked`. Разово: с версией пакета, для которой есть запись RustSec, во временной копии `Cargo.lock` проверка завершается ошибкой.
- [x] Коммит: `Проверять зависимости на уязвимости и сборку программы без dev-зависимостей`

**Готово, когда** ручной запуск `advisories` проходит, а для кэша в журнале есть вывод с датами.

### 13.8. Документация соответствует 0.2.6

**Важность:** средняя · **Зависит от:** 1.2, 13.6, 13.7 · **Находки:** x-ci-docs-07, f-modes-network-11, x-ci-docs-08, x-ci-docs-09, x-ci-docs-10, x-ci-docs-12

**Что не так.** Инструкция сервера предлагает скачать 0.2.3, и администратор получает сервер старше рабочих мест. README, TODO, дорожная карта и планы описывают состояние до 0.1.0. В корне лежит файл передачи от 16 ноября с отменёнными указаниями, например отправлять изменения в `main` без вопросов.

**Решение по файлам.** Если к началу задачи вышла версия новее 0.2.6, писать по ней.

| Файл | Что исправить |
| --- | --- |
| `docs/server-deploy.md:9-21` | Заголовок «Готовые архивы» без номера, ссылка на `https://github.com/Scryptor/MyWork2/releases/latest`. Команды через переменную: `version=…` (номер со страницы выпуска), `sudo docker load -i "13-MyWork-Server_${version}_docker_amd64.tar.gz"`, `sudo docker image tag "mywork-server:$version" mywork-server:local`. Написать, что версия сервера должна совпадать с рабочими местами, а файлы Compose берутся из тега той же версии. Оба прежних якоря сохранить, добавить `готовые-архивы-023` для старых ссылок. Заголовки «Windows», «Linux с systemd» и «Подключение рабочих мест» не менять. |
| `README.md:85` | «В рабочей версии есть» → «В MyWork есть»: касса вышла в 0.2.4. |
| `docs/superpowers/plans/TODO.md:14-28` | Раздел «Что закрыть до первого стабильного выпуска» убрать. Таблица и большая часть проверок уже есть в тематических разделах. Перенести два пункта, которых там нет: сценарии из `docs/mobile.md`, «Проверка на телефоне мастерской», — в «Работа с телефона»; восстановление из окна запуска на установленных сборках трёх ОС — в «Резервные копии и перенос». |
| `docs/superpowers/plans/TODO.md:455`, `:616` | «В рабочей версии есть» → «В программе есть». «К проектированию вернёмся после первого стабильного выпуска» → «Срок не выбран». |
| `docs/superpowers/plans/README.md:5` | Вводный абзац: выполнены планы 1–10, последний выпуск — 0.2.6, ссылка на `docs/releases/README.md`. Убрать ссылку на удалённый раздел TODO и «рабочую версию». Планы `2026-12-12-workshop-six` и `2026-12-12-print-checks` упомянуты только здесь и в удаляемом разделе TODO: перенести их в список ниже. |
| `docs/superpowers/plans/README.md`, «Выполненные планы» | Добавить недостающие планы списком по выпускам, по строке на план (перечень ниже). |
| `docs/superpowers/plans/2026-12-14-vps.md:3` | Вместо «Все задачи ниже пока открыты» — «План выполнен, установка вышла в 0.1.6. Флажки в нём не отмечали». Сами флажки не трогать. |
| `docs/superpowers/plans/2026-12-19-stock-catalog.md:3` | «Импорт и копирование реализованы в локальной ветке» → «Импорт и копирование вышли в 0.2.6». |
| `.github/workflows/ci.yml:163-165` | «the installers come with plan 11» → установщики собирает `desktop-release.yml`. |
| `CONTRIBUTING.md:25` | Вместо «запускает два сервера» — тесты поднимают отдельные экземпляры `mw-server` на портах начиная с 4173, список в `apps/ui/playwright.config.ts` и `apps/ui/e2e/support/fresh.ts`. Число не указывать. Порты должны быть свободны. |
| `docs/development/frontend.md` | Раздел «Особенности библиотек» — то, что верно в `resume.md` и больше нигде не записано: `layers.open()` внутри `$effect` вызывать через `untrack`; TypeScript держать на 6.0.x, пока svelte-check и typescript-eslint не поддерживают 7; подсказку bits-ui вешать на сам фокусируемый элемент; широкие панели открывать после навигации, иначе WebKit теряет каретку. Каждый пункт сверить с кодом, неподтверждённый не переносить. |

Планы, которых нет в дорожной карте (файлы в `docs/superpowers/plans/`, выпуск — по первому тегу с планом, сверить с `docs/releases/<версия>.md`):
- до 0.1.0 — `2026-12-06-report-order-details`, `2026-12-06-intake-suggestions`;
- 0.1.0 — `2026-12-12-workshop-six`, `2026-12-12-print-checks`;
- 0.1.2–0.1.5 — `2026-12-13-order-folders`, `2026-12-13-order-panel`, `2026-12-13-stock-categories`, `2026-12-13-update-notes`, `2026-12-13-stock-points`, `2026-12-13-lan-phone`;
- 0.1.7–0.1.10 — `2026-12-14-order-debts`, `2026-12-15-checklists`, `2026-12-15-checklist-clarity`, `2026-12-15-checklist-ports-and-models`, `2026-12-15-order-dates`, `2026-12-15-version-warning`, `2026-12-15-window-state`, `2026-12-15-local-macos-releases`, `2026-12-15-master-rates`;
- 0.2.1–0.2.2 — `2026-12-16-issue-dialog`, `2026-12-16-partner-order-number`, `2026-12-16-stock-compatibility`, `2026-12-16-intake-form`, `2026-12-16-sidebar-pinning`;
- 0.2.5 — `2026-12-18-continuous-journal`, `2026-12-18-diagnostic-report`, `2026-12-18-heic-gallery`, `2026-12-18-imei-tac` (вместе с `2026-12-18-imei-tac-discussion`), `2026-12-18-vps-access-and-journal-save`;
- 0.2.6 — `2026-12-19-stock-catalog`, `2026-12-19-stock-operations`, `2026-12-19-stock-panel`.

**Решение владельца:** удалить `resume.md` из репозитория? Файл устарел, противоречит `AGENTS.md` и содержит сведения о рабочем компьютере автора, которым не место в публичном репозитории. По умолчанию: не удалять, а добавить первой строкой «Документ устарел и сохранён как история. Действуют `AGENTS.md` и `docs/development.md`» — так новый исполнитель не примет старые указания, а решение об удалении остаётся за владельцем. Удаление не уберёт файл из истории git.

**Решение владельца:** нужны ли в репозитории эскизы значков `output/imagegen` (41 МБ, ни сборка, ни документация их не используют)? По умолчанию: файлы оставить, а в `apps/desktop/scripts/build-macos.sh` исключить `output` из `git archive` рядом с `legacy`, чтобы сборка Mac их не копировала. Если не нужны — владелец сохраняет их у себя, затем папка удаляется и `/output/` добавляется в `.gitignore`. Историю git не переписывать.

- [x] Тест: `apps/desktop/scripts/versions.test.mjs`, «инструкция сервера не привязана к номеру выпуска» — в разделе «Готовые архивы» нет `v<число>` и `MyWork-Server_<число>`. До исправления падает.
- [x] Исправления по таблице и два варианта по умолчанию.
- [x] Проверки: `node --test scripts/*.test.mjs` из `apps/desktop` (упаковщик читает `server-deploy.md`); `rg "рабочей версии|первого стабильного выпуска" README.md docs/superpowers/plans/README.md docs/superpowers/plans/TODO.md` ничего не находит; `rg "что-закрыть-до-первого" docs -g '!**/2026-12-20-review*'` ничего не находит (сам этот план содержит искомую строку); все относительные ссылки и якоря в изменённых файлах открываются. Сборку и тесты программы не запускать.
- [x] Коммит: `Привести документацию к версии 0.2.6`

**Готово, когда** по инструкции сервера ставится последний выпуск, а README, TODO и дорожная карта не называют выпущенное будущим.

## Завершение этапа

- [ ] Проверки этапа целиком, с `MW_TEST_PG_URL`: из корня и из `apps/desktop/src-tauri` — `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --workspace --locked`, `cargo test --workspace --locked`; из `apps/ui` — `npm run verify && npm run test:e2e`; из `apps/desktop` — `npm run licenses`, `node --test scripts/*.test.mjs`; из корня — `cargo deny check licenses advisories`.
- [ ] Прогон CI на ветке и ручной запуск `advisories` зелёные.
- [ ] Итог этапа записан в журнал: что проверено, что осталось непроверенным (в том числе настоящая сборка Mac), ответы или значения по умолчанию на два вопроса владельцу.
