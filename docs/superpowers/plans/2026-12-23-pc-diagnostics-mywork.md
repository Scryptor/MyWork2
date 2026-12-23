# План интеграции MyWork Diagnostics с MyWork

> Для исполнителя — применять `superpowers:executing-plans` или `superpowers:subagent-driven-development`. Проходить задачи по порядку, отмечать проверенные шаги.

**Цель** — принять результаты диагностики с ПК или флешки, сверить, сохранить в нужном заказе, сравнить с предыдущими и раздавать проверенный архив с главного компьютера мастерской.

**Архитектура** — единый декодер v1 и расчёты на Rust в библиотеке переносной программы. Квитанции и исходные байты хранятся транзакционно. Авторизованный API обслуживает сотрудников. Отдельная ограниченная точка входа на основном HTTPS-порту настольного хоста обслуживает отправителя, локальная страница скачивания слушает свой порт.

**Технологии** — Rust 1.95, SeaORM, SQLite и PostgreSQL, Axum, rustls, Tauri, Svelte 5, Playwright, Win32. Сборщик датчиков .NET 10 входит в архив Windows.

**Основание** — [проект приёмника и обмена](../specs/2026-12-23-pc-diagnostics-mywork-design.md) и [формат v1](../specs/2026-12-22-pc-diagnostics-report.md). [Автономный этап](2026-12-22-pc-diagnostics.md) завершён отдельной пробной версией. Ограничение первого этапа на изменение MyWork снято.

## Общие ограничения

- [Правила проекта](../../../AGENTS.md). Сначала тест и его падение, затем код. Каждую проверку БД выполнять с `all_backends()` на SQLite и выделенном PostgreSQL 17 через `MW_TEST_PG_URL`. Не трогать реальные базы, сеть, установленную программу и выпуски.
- Новая миграция. Доступ к БД через `mw-db` и `mw-core`, запись через `Core::begin_write()`, время предприятия через `Core::now()`, сроки через `Core::now_utc()`. Сотрудник имеет `OrdersEdit`, перенос дополнительно требует `OrdersDelete`. Настройки хоста требуют `SettingsManage` и `UsersManage`. Диагностика не получает права сотрудника.
- Входной ZIP до 64 МиБ, JSON до 4 МиБ, измерения до 48 МиБ. Ключ повтора на всю базу — UUID и редакция, проверяется SHA-256 исходника и предложенная привязка. Предел входящих — 100 и 512 МиБ, из них для сети 90 и 448 МиБ. Ожидание до 14 суток, квитанция отказа до 90 суток.
- Поиск UDP 37409, защищённый обмен на порту настольного хоста, разовый допуск до 120 с, максимум две передачи. Отдельный TCP 37410 по умолчанию для страницы на частном адресе. Пробная версия допускается к раздаче только по точной закреплённой сумме и с предупреждением.
- Только вымышленные файлы из `apps/pc-diagnostics/tests/fixtures/v1/` и собственных испытаний. Условия подписания, UAC, автоотправки и допуска реальной нагрузки не ослаблять. Установку .NET на ПК не требовать.
- Ниже команды выполняются из корня. Для `apps/ui`, `apps/pc-diagnostics` и `apps/desktop/src-tauri` указан переход в свой каталог. Каждая задача завершается проверкой diff, только её файлы попадают в локальный коммит. Не включать ранее сделанные изменения лицензирования.

## Что особенно проверить

1. Повтор из другого канала в момент потери сетевого ответа и тот же снимок для соседнего заказа. Должна остаться одна квитанция.
2. Устаревший просмотр при параллельной правке заказа, отказе или переносе. Решение не должно примениться к другой карточке.
3. Пропущенная секунда, неподтверждённая попытка проверки, одинаковые имена разных GPU. Нельзя выводить улучшение без оснований.
4. Подмена хоста между подтверждением и отправкой, старая очередь на другом ПК, поздний ответ после смены осмотра. Данные не уходят автоматически.
5. Смена сетевого адаптера, конфликт порта с телефоном, недействительный пакет замены. CRM продолжает работать, чужой сети архив недоступен.

## Карта изменений

В `crates/mw-db` описываем схему и перенос, в `crates/mw-core/src/attachments/diagnostics` — снимки, решения и их представление, в `crates/mw-api` — контракт сотрудника. Переносная библиотека `apps/pc-diagnostics/src` даёт общий формат, отдельный клиент связи и окно Windows. В `apps/desktop/src-tauri/src/network` размещаем обработчик приёма и локальную страницу. В `apps/ui/src/lib/diagnostics` собираем входящие, карточку и сравнение, в `apps/ui/src/lib/settings` — управление сетью. Генерируемые файлы контракта меняются вместе с API. Изменения зависимостей отражаются во всех затронутых файлах блокировки и перечне компонентов.

---

## Задача 1. Схема квитанций и исходных снимков

**Файлы** — В `crates/mw-db/src/` добавить `migration/m20261223_000001_diagnostics.rs`, `entity/diagnostic.rs` и `entity/diagnostic_chunk.rs`, прописать в обоих `mod.rs` и `transfer.rs`. В `crates/mw-core/src/import/write.rs` учесть полную замену. Тесты в `crates/mw-db/tests/diagnostics.rs`.

**Интерфейс** — Две сущности `diagnostic::Model` с целочисленным ID, секретным UUID квитанции, состоянием, целями, контрольными суммами, датами и кратким описанием и `diagnostic_chunk::Model` с ключом `(diagnostic_id, part)` и `Vec<u8>`. Пара `(report_id, revision)` уникальна.

- [ ] Написать проверку. `diagnostics_schema` проверяет `assert!(duplicate.is_err())`, `assert!(orphan.is_err())`, `assert_eq!(restored.bytes, bytes)` для двоичных нулей. В `diagnostics_transfer` проверить перенос исходной последовательности SQLite → PostgreSQL и соответствие состава таблиц.
- [ ] Выполнить `cargo test -p mw-db --test diagnostics`. Ожидается, что нет таблицы или сущности.
- [ ] Добавить миграцию после миграции телефонов, каскад частей при удалении квитанции и ссылку только принятой записи на заказ. Включить обе таблицы в перенос в порядке зависимостей и удалить при полной замене до заказов.
- [ ] Проверить результат командой `cargo test -p mw-db --test diagnostics`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Создать хранилище квитанций и исходных отчётов диагностики».

## Задача 2. Проверенный импорт файла, повтор и хранение

**Файлы** — `Cargo.toml`, `crates/mw-core/Cargo.toml`, `apps/pc-diagnostics/Cargo.toml`, `crates/mw-core/src/{lib.rs,core.rs,attachments/mod.rs,attachments/diagnostics/{mod,store,types}.rs}`, `crates/mw-core/tests/diagnostics.rs`.

**Интерфейс** — Использовать `pcd::report::decode(Cursor::new(&bytes))` и модели задачи 1. Методы `Core::import_diagnostic(&self, actor: &Actor, order_id: Option<i64>, bytes: Vec<u8>) -> Result<DiagnosticReceipt, CoreError>`, `diagnostic_original(&self, actor: &Actor, id: i64) -> Result<Vec<u8>, CoreError>` и `prune_diagnostics(&self) -> Result<u64, CoreError>`. Отдельная дорожка сети не принимает Actor из клиента.

- [ ] Написать проверку. `diagnostic_import` для файлов 01–09 проверяет `assert_eq!(again.id, got.id)`, `assert_eq!(original, bytes)`, `assert!(other_order.is_err())`. Добавить пустой заказ 03, параллельный повтор, другую упаковку того же ключа, недоступные права, пределы количества и объёма, истечение 14 и 90 суток, повреждение части и защиту принятого снимка.
- [ ] Выполнить `cargo test -p mw-core --test diagnostics`. Ожидается, что методы импорта ещё не определены.
- [ ] Подключить библиотеку пути без второго рабочего пространства в корне. Разбирать вне блокировки записи с ограниченной параллельностью. Одной транзакцией проверить повтор, лимит, разместить части по 256 КиБ и квитанцию. Хранить отдельное предложение снаружи отчёта. Очистка оставляет только минимальную квитанцию отказа. Запускать её при обслуживании и перед поступлением.
- [ ] Проверить результат командой `cargo test -p mw-core --test diagnostics`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Принимать проверенные файлы диагностики без дублирования редакций».

## Задача 3. Выбор заказа, решение и история

**Файлы** — `crates/mw-core/src/attachments/diagnostics/{review,types,mod}.rs`, `crates/mw-core/src/orders/mod.rs`, `crates/mw-core/tests/{diagnostics,backups_restore}.rs`.

**Интерфейс** — Использовать `DiagnosticReceipt` задачи 2. Методы `Core::diagnostics(&self, actor: &Actor, filter: DiagnosticFilter) -> Result<DiagnosticPage, CoreError>`, `diagnostic_target(&self, actor: &Actor, id: i64, order_id: Option<i64>) -> Result<DiagnosticTarget, CoreError>`, `decide_diagnostic(&self, actor: &Actor, id: i64, decision: DiagnosticDecision) -> Result<DiagnosticReceipt, CoreError>`. Различать принять, отклонить, перенести.

- [ ] Написать проверку. `diagnostic_decisions` проверяет `assert_eq!(approved.order_id, Some(order.id))`, `assert_eq!(after_reject.version, before.version)`, `assert!(stale.is_err())`. Проверить номер, UPC-A, два старых одинаковых штрихкода, чужую модель, отсутствие серийного номера, удаление, два одновременных решения, две редакции и перенос с правами и причиной. Восстановить оригинал из резервной копии.
- [ ] Выполнить `cargo test -p mw-core --test diagnostics --test backups_restore`. Ожидается, что нет просмотра и операции решения.
- [ ] Найти предложения среди живых заказов через `normalize_scanned`. Перепроверить версии и подтверждение предупреждений под блокировкой записи. Одно событие истории на затронутый заказ, повтор без изменений. При отказе очистить содержимое. После переноса старый заказ теряет файл. Не менять предложение отправителя. Удалённый заказ скрывает принятые материалы.
- [ ] Проверить результат командой `cargo test -p mw-core --test diagnostics --test backups_restore`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Сверять диагностику с заказом и сохранять решения мастера».

## Задача 4. Подробности проверки и сравнение

**Файлы** — `apps/pc-diagnostics/src/ui/{mod,summary,compare}.rs`, `crates/mw-core/src/attachments/diagnostics/{view,comparison,types,mod}.rs`, `crates/mw-core/tests/diagnostic_views.rs`.

**Интерфейс** — Из задачи 2 взять проверенный снимок, из задачи 3 — видимость и цель. `Core::diagnostic_view(&self, actor: &Actor, id: i64) -> Result<DiagnosticView, CoreError>`, `diagnostic_comparison(&self, actor: &Actor, before: i64, after: i64, order_id: i64) -> Result<DiagnosticComparison, CoreError>` и `diagnostic_series(&self, actor: &Actor, id: i64, channel: u32) -> Result<DiagnosticSeries, CoreError>`.

- [ ] Написать проверку. `diagnostic_views` проверяет `assert_eq!(cpu.delta, Some(-22.0))`, `assert_eq!(gpu.delta, Some(-15.0))`, `assert_eq!(points.len(), 901)` для 01 и 02, клавиатуру 03 без датчиков, пропуск, смену источника и GPU, новую неисправность, попытки проверок и сравнение до принятия. Исключить сравнение с чужим заказом.
- [ ] Выполнить `cargo test -p mw-core --test diagnostic_views`. Ожидается, что нет методов просмотра.
- [ ] Переиспользовать русские названия и алгоритм `pcd::report::compare`, `aligned_series` и `interval`. Передавать типизированные строки проверок, устройств, свойств, событий и условий. Давать одну линию с границами фаз и разрывами. Маркировать имитацию, отсутствующие значения, неприменимость разницы и причины.
- [ ] Проверить результат командой `cargo test -p mw-core --test diagnostic_views`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Показывать состав отчёта и сравнивать прогоны по исходным замерам».

## Задача 5. Контракт сотрудника и перенос файлов через API

**Файлы** — `crates/mw-api/src/{routes/{mod,diagnostics},middleware,contract}.rs`, `crates/mw-api/{openapi.json,bindings/}`, `crates/mw-api/tests/diagnostics.rs`.

**Интерфейс** — Сопоставить типам задач 2–4 `GET /api/v1/diagnostics`, `POST /import`, `GET /{id}`, `GET /{id}/target`, `POST /{id}/decision`, `GET /{id}/original`, `GET /{id}/series` и `GET /{id}/compare` под тем же префиксом. Лимит и смещение, ID положительные. Типы TS и OpenAPI выводить из Rust.

- [ ] Написать проверку. `diagnostics_api` проверяет `assert_eq!(status, StatusCode::FORBIDDEN)`, `assert_eq!(downloaded, bytes)`, запрет простых типов, предел 64 МиБ, неизвестные поля, отсутствие маршрутов анонимного приёма и кеширования. Пройти импорт, список, цель, решение и сравнение через роутер.
- [ ] Выполнить `cargo test -p mw-api --test diagnostics --test contract --test stack`. Ожидается, что нет маршрута импорта.
- [ ] Добавить отдельную группу `#[inline(never)]`, установить предел двоичного тела до извлечения и проверку полномочий до чтения. Получить контракт через `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`. Сверить поля и запустить без обновления.
- [ ] Проверить результат командой `cargo test -p mw-api --test diagnostics --test contract --test stack`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Открыть сотрудникам типизированный API диагностики и скачивание оригинала».

## Задача 6. Протокол приёма и выдачи статуса без доступа в CRM

**Файлы** — `apps/pc-diagnostics/src/delivery/{wire,mod}.rs`, `crates/mw-core/src/attachments/diagnostics/{network,mod}.rs`, `crates/mw-core/tests/diagnostic_delivery.rs`.

**Интерфейс** — Общие типы `Offer`, `Submission`, `Proof`, `Reply` в `pcd::delivery::wire`. `Core::receive_diagnostic(&self, intent: Submission, bytes: Vec<u8>) -> Result<Reply, CoreError>` и `diagnostic_status(&self, proof: Proof) -> Result<Reply, CoreError>` на основе импорта и решений задач 2 и 3. Ответ содержит только идентификатор, подтверждение реквизитов и состояние либо безопасный код ошибки.

- [ ] Написать проверку. `delivery_is_idempotent` проверяет `assert_eq!(from_file.id, from_network.id)` по внутренним данным, `assert_eq!(reply.status, ReceiptStatus::PendingReview)` и затем отказ или принятие. Проверить обрыв и гонку двух каналов, неверный SHA-256, заказ, этап, версию, предложение пустому файлу, чужое доказательство, ответ при несуществующем заказе и квоту.
- [ ] Выполнить `cargo test -p mw-core --test diagnostic_delivery --test diagnostics`. Ожидается, что нет протокола приёма.
- [ ] Проверить поля и сумму до фиксации, цель обязательна. Квитанцию отдавать только с совпавшими реквизитами. Выделить интерфейс разового допуска. При повторе не создавать копию, не выдавать внешнему ПК ни внутренний ID, ни детали поиска.
- [ ] Проверить результат командой `cargo test -p mw-core --test diagnostic_delivery --test diagnostics`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Объединить сетевую доставку и импорт по одному ключу отчёта».

## Задача 7. Клиент с проверкой сертификата и версия для Windows

**Файлы** — `apps/pc-diagnostics/{Cargo.toml,Cargo.lock,src/delivery/{client,transport,mod}.rs,tests/connected.rs,packaging/notices.ps1}`.

**Интерфейс** — `inspect_recipient(address: SocketAddr) -> Result<Recipient, DeliveryError>`, `Recipient::fingerprint(&self) -> String`, `impl Transport for Recipient` с `send(&self, item: &PendingSend) -> Result<Receipt, DeliveryError>` и `Recipient::status(&self, receipt: &Receipt) -> Result<Receipt, DeliveryError>`. Использовать протокол задачи 6 и `PendingSend::read_verified`.

- [ ] Написать проверку. `connected_tls` проверяет `assert_eq!(application_bytes_before_confirmation, 0)`, `assert!(matches!(err, DeliveryError::Untrusted))`, `assert_eq!(body, original)`. Добавить истечение сертификата, несовместимую версию, новый IP с тем же сертификатом, неверную квитанцию, тайм-аут, перенаправление и потерю ответа.
- [ ] Выполнить `cd apps/pc-diagnostics && cargo test --test connected --test delivery`. Ожидается, что клиент ещё не определён.
- [ ] Перевести клиент на rustls с явным поставщиком ring и ограниченным HTTP/1.1. Использовать фиксированный IP, полную проверку закреплённого сертификата, подписи, срока, локального имени, без системного прокси. До отправки взять допуск, ограничить время и размер ответов. Поднять версию диагностики до 0.2.0, оставить формат v1 и очередь 0.1.0.
- [ ] Проверить результат командой `cd apps/pc-diagnostics && cargo test --test connected --test delivery`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Проверять адресата и отправлять исходный снимок по HTTPS».

## Задача 8. Защищённый приём на настольном хосте

**Файлы** — `apps/desktop/src-tauri/{Cargo.toml,Cargo.lock,src/network/{host,mod,diagnostics,diagnostics/receive,tests/diagnostics}.rs}`. Изменения в `crates/mw-core` только для узкого интерфейса доступа и обслуживания.

**Интерфейс** — Из задач 6 и 7 использовать общие сообщения и клиент. `Receiver::route(&self, router: Router) -> Router` только для основного HTTPS хоста. `POST /pc-diagnostics/v1/offer`, `POST /pc-diagnostics/v1/upload`, `POST /pc-diagnostics/v1/status`. Ограниченный вход, тайм-аут и проверка адреса действуют до чтения тела.

- [ ] Написать проверку. `diagnostics_receiver` проверяет `assert_eq!(remote.id, retry.id)`, `assert_eq!(reply.status, ReceiptStatus::Accepted)`. Настоящий TLS хоста с временной БД и клиентом, отрыв после записи, повтор с флешки, истёкший и повторный допуск, чужой адрес, смена подсети, неверный тип, лимиты, перезапуск, отключение, запрет через телефон.
- [ ] Выполнить `cd apps/desktop/src-tauri && cargo test --lib diagnostics`. Ожидается, что нет маршрута или обработчика.
- [ ] Разрешить приём только на выбранном локальном адаптере в своей подсети. Адрес соединения получать от TCP, проверять текущую маску и состояние службы. Два параллельных чтения, не более 120 секунд на допуск и конечный срок тела. Ограничить число попыток и объём памяти до заполнения очереди. При отключении отзывать допуски. Защитить смену базы через `try_hold_api_access`.
- [ ] Проверить результат командой `cd apps/desktop/src-tauri && cargo test --lib diagnostics`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Принимать снимки по сети на главном компьютере мастерской».

## Задача 9. Отправка из окна Windows и работа с квитанцией

**Файлы** — `apps/pc-diagnostics/src/ui/{mod,actions,send,send/draw,window}.rs`, `apps/pc-diagnostics/src/delivery/receipts.rs`, `apps/pc-diagnostics/tests/connected_ui.rs`.

**Интерфейс** — Получатель и квитанция задачи 7 подключаются к `reduce(view: &mut ViewState, event: UiEvent) -> Vec<Effect>`. Добавить раздельные фоновые эффекты сверки, отправки и запроса статуса, привязанные к снимку и текущему осмотру. Состояние согласуется через `reconcile`.

- [ ] Написать проверку. `connected_ui` проверяет `assert_eq!(uploads, 1)` на нужном автоматическом событии и `assert_eq!(uploads, 0)` при простом открытии файла, смене цели, позднем ответе и восстановлении очереди. Покрыть старую очередь, просмотр без номера, ошибку записи, ручную отправку, повтор, конечную квитанцию и отсутствие сети.
- [ ] Выполнить `cd apps/pc-diagnostics && cargo test --locked`. Ожидается, что отсутствуют действия сверки и доставки.
- [ ] После выбора адресата подготовить сверку без передачи реквизитов. Дать явно согласиться до события. Отправлять только после успеха сохранения и повторной проверки очереди. Различать отсутствие подтверждения, ожидание проверки и окончательное решение. Обновлять статус своей квитанции, не отправляя архив повторно. Проверить настоящее окно при 100 и 150 процентах.
- [ ] Проверить результат командой `cd apps/pc-diagnostics && cargo test --locked`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Добавить отправку, сверку получателя и состояние решения в окне диагностики».

## Задача 10. Проверенный архив и отдельная страница скачивания

**Файлы** — `apps/pc-diagnostics/packaging/{build,check,notices}.ps1`, `apps/desktop/src-tauri/src/network/diagnostics/{package,page}.rs`, `apps/desktop/src-tauri/src/network/tests/diagnostics.rs`.

**Интерфейс** — Взять готовую Windows-сборку задачи 9. `Package::verify(bytes: Vec<u8>) -> Result<Package, String>`, `Package::install(&self, data: &Path) -> Result<(), String>`, `page::router(host: String, package: ...) -> Router`. Описание и ссылка доступны на `/` и фиксированном маршруте скачивания. Точный SHA-256 пробного ZIP известен хосту.

- [ ] Написать проверку. `diagnostics_page` проверяет `assert_eq!(download, original)`, `assert_eq!(status, StatusCode::NOT_FOUND)` для лишних путей, запрет чужого Host, порта CRM и обращения к каталогу, `assert_eq!(active, old)` после порчи пакета. В приёмке подставить реальный ZIP и проверить контрольную сумму скачивания.
- [ ] Выполнить `cd apps/desktop/src-tauri && cargo test --lib diagnostics`. Ожидается, что страницы или проверки архива ещё нет.
- [ ] Собрать и перепроверить автономный ZIP с модулем .NET, проверить перечень компонентов и опубликовать только локальный результат задания. Встроить в хост каталог контрольных сумм. Проверять архив при выборе и на старте, хранить проверенные неизменяемые байты. Отдавать версию, размер, требования, сведения о подписи и контрольную сумму. Сохранять прежний пакет при ошибке замены.
- [ ] Проверить результат командой `cd apps/desktop/src-tauri && cargo test --lib diagnostics`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Раздавать проверенный архив Windows с отдельной страницы локальной сети».

## Задача 11. Управление службой на хосте и параметры сети

**Файлы** — `apps/desktop/src-tauri/src/{lib,network/{mod,host,ports,diagnostics,diagnostics/settings,tests/diagnostics}}.rs`, `apps/ui/src/lib/platform/{network,tauri,fake-desktop}.ts`, `apps/ui/src/lib/settings/{Network,DiagnosticNetwork}.svelte`, `apps/ui/src/lib/settings/DiagnosticNetwork.test.ts`.

**Интерфейс** — Настройки задач 8 и 10. Команды Tauri `diagnostics_status`, `configure_diagnostics`, `install_diagnostics_package`, `open_diagnostics_page` используют `Network`, защищённую сессию и типы `DiagnosticConfig`, `DiagnosticStatus`. UI получает согласованные состояние и ссылки только от хоста.

- [ ] Написать проверку. `diagnostics_settings` и `DiagnosticNetwork.test.ts` проверяют `assert_eq!(port, 37410)`, `expect(copy).toBeEnabled()`, недоступность для клиента, старый и новый хост, два адаптера, замену сети, конфликт с телефоном, запуск без архива, остановку и сохранение явного отказа.
- [ ] Выполнить `(cd apps/desktop/src-tauri && cargo test --lib diagnostics) && (cd apps/ui && npm run test -- DiagnosticNetwork network)`. Ожидается, что нет настроек или компонента.
- [ ] Задействовать механизм остановки Host и выбора свободного порта. При недоступности адреса, пакета или порта CRM запускается. Не менять прежнюю конфигурацию при ошибке. Проверять полномочия, принимать файл только через нативный выбор. Дать два выключателя, выбор адреса и порта, сверку отпечатка, замену ZIP и копирование или открытие текущего URL.
- [ ] Проверить результат командой `(cd apps/desktop/src-tauri && cargo test --lib diagnostics) && (cd apps/ui && npm run test -- DiagnosticNetwork network)`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Управлять приёмом и раздачей диагностики в настройках сети».

## Задача 12. Предпросмотр, результаты и графики в MyWork

**Файлы** — `apps/ui/src/lib/api/diagnostics.ts`, `apps/ui/src/lib/diagnostics/{ReportView,Comparison,Chart}.svelte`, `apps/ui/src/lib/diagnostics/{chart,chart.test,ReportView.test}.ts`, `apps/ui/src/lib/i18n/ru.ts`.

**Интерфейс** — Типы задачи 5 из `$api/`. Вызовы через `#lib/api/client.js`. `ReportView` принимает `report: DiagnosticView`, `orderId: number | null` и список ранее принятых снимков. `Comparison` принимает `comparison: DiagnosticComparison`. `Chart` получает одну или две `DiagnosticSeries`.

- [ ] Написать проверку. `ReportView.test.ts` и `chart.test.ts` проверяют `expect(screen.getByText('−22 °C')).toBeVisible()`, `expect(segments).toHaveLength(2)` для пропуска, смену пары до завершения запроса, неподтверждённую попытку, имитацию, отсутствие серийного номера и клавиатуру без датчиков.
- [ ] Выполнить `cd apps/ui && npm run test -- src/lib/diagnostics`. Ожидается, что нет экрана отчёта.
- [ ] Показать сводку, попытки, результаты, устройства и исходные строки с отложенным раскрытием. Сравнение по выбору, разрывы и фазы, график с общей шкалой и числовой альтернативой. Длинные серии уместить в окно, сохраняя кратковременные экстремумы. Отдельно маркировать причины несопоставимости и досрочную остановку. Предусмотреть загрузку оригинала.
- [ ] Проверить результат командой `cd apps/ui && npm run test -- src/lib/diagnostics`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Показывать и сравнивать отчёты диагностики в MyWork».

## Задача 13. Уведомление, входящие, решения и карточка заказа

**Файлы** — `apps/ui/src/lib/diagnostics/{inbox.svelte,review,review.test,Inbox.test}.ts`, `apps/ui/src/lib/diagnostics/{Inbox,Review,OrderDiagnostics}.svelte`, `apps/ui/src/lib/orders/OrderPanel.svelte`, `apps/ui/src/routes/(app)/{+layout,orders/[id]/+page}.svelte`.

**Интерфейс** — На основе задач 5 и 12. `openDiagnostics(orderId?: number): void` открывает входящие или раздел заказа. `OrderDiagnostics` принимает `orderId: number`. Состояние `Inbox` ограничено текущим входом. Один `Review` сверяет цель и принимает решение по версии.

- [ ] Написать проверку. `Inbox.test.ts` и `review.test.ts` проверяют `expect(accept).toBeDisabled()` до подтверждения расхождения, `expect(accept).toHaveAccessibleName('Принять в заказ № 1050')`, отзыв прав, выход, переключение заказов, запоздалый ответ, повторную подачу, отказ, перенос и отмену выбора файла.
- [ ] Выполнить `cd apps/ui && npm run test -- src/lib/diagnostics OrderPanel`. Ожидается, что не открывается очередь или отсутствует действие.
- [ ] Встроить в общий экран индикатор, обновление входящих и уведомление без кражи фокуса. Импортировать из карточки и без номера. Предложить живой заказ, явно сверить спорные сведения. Отдельный диалог переноса с причиной. Показывать дату, редакцию, автора, заметку и сравнение. Сохранять текущие несохранённые правки заказа.
- [ ] Проверить результат командой `cd apps/ui && npm run test -- src/lib/diagnostics OrderPanel`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Принимать диагностику из входящих и в карточке заказа после сверки».

## Задача 14. Сквозные сценарии, поставка и руководство мастерской

**Файлы** — `apps/ui/e2e/diagnostics.spec.ts`, `apps/pc-diagnostics/docs/{delivery,acceptance}.md`, `docs/pc-diagnostics.md`, `docs/superpowers/plans/{README,TODO}.md`, `apps/ui/static/licenses/{README,RUST,NOTICES}.txt` при изменении состава. Внешние архивы и протокол размещать вне Git.

**Интерфейс** — Проверить задачи 1–13 совместно. В `e2e/support/server.mjs` использовать штатный запуск сервера с временной БД. Настоящие архивы и примеры v1 вводить через пользовательский интерфейс. Настольный HTTPS и отдельную страницу проверять с настоящими обработчиками на изолированном соединении.

- [ ] Написать проверку. `diagnostics.spec.ts` проверяет `await expect(approved).toHaveCount(1)` после повтора, `await expect(page.getByText('−22 °C', { exact: true })).toBeVisible()`, недоступность принятия чужой цели, скачивание тех же байтов, переход из уведомления, исход без номера, отклонение и обновление второго окна. Проверить перенос и мобильную раскладку.
- [ ] Выполнить `cd apps/ui && npx playwright test diagnostics.spec.ts`. Ожидается, что до исправления выявленных несоответствий сценарии должны указывать на конкретное расхождение, готовое поведение может сразу пройти сквозной контроль.
- [ ] Исправлять выявленные ошибки после воспроизведения. Перепроверить подлинные примеры 0.1.0, текущую сборку 0.2.0, контрольные суммы и состав поставки хоста. Уточнить инструкции, поддержку ОС, шаги для мастера, лабораторные результаты и оставшиеся физические проверки. Проверить ссылки, изображения и diff.
- [ ] Проверить результат командой `cd apps/ui && npx playwright test diagnostics.spec.ts`. Ожидается успешное завершение всех указанных проверок.
- [ ] Проверить состав правок и сохранить коммит «Проверить оба канала доставки и описать диагностику для мастерской».

## Итоговая проверка

По [руководству](../../development/testing.md) пройти применимые проверки. Для корневого Rust и отдельно Tauri выполнить `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --workspace`, `cargo test --workspace`. Проверить фильтр на 20 000 клиентов. Для `apps/ui` выполнить `npm run verify` и `npm run test:e2e` на свежей сборке настоящего сервера в Chromium и WebKit. Для `apps/pc-diagnostics` выполнить `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` и проверить пакет Windows x64. Ожидается завершение команд с кодом 0. Уже прошедшие проверки переиспользовать для неизменных компонентов. Непройденное вынести в отдельный список с причинами. Сохранить архивы, протокол и документацию, выполнить [очистку](../../development/cleanup.md).
