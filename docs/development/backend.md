# Сервер, данные и контракт API

[Общие правила разработки](../../AGENTS.md#разработка) · [Проверки Rust и БД](testing.md#объём-по-изменениям)

## Права и запись

- В рабочем коде получайте `Actor` из `Core::authenticate` или `Actor::unrestricted`. Методы `Actor::for_tests` и `Core::db()` используйте только в тестах с [фичей `testing`](../../crates/mw-core/Cargo.toml).
- Ограничитель попыток входа учитывает попытку при допуске к проверке. Если считать попытки по результату, параллельные запросы смогут обойти ограничение.
- При записи через `Core::begin_write()` правка без изменений не создаёт версию и запись в журнале. Устаревшая `version` в такой правке не даёт HTTP 409.
- Храните телефоны клиента списком `client_phones`. Первый номер в списке — основной. Гарантия заказа — текст и выводимый срок.

## Вложения

Работайте с файлами только через [`mw-core::attachments`](../../crates/mw-core/src/attachments/), с путями — через [`store::resolve`](../../crates/mw-core/src/attachments/store.rs). Передавайте содержимое файла в теле запроса `application/octet-stream`. Для защиты от CSRF запрещены `multipart/form-data` и другие «простые» типы запросов.

## Поиск

Увеличивайте `SEARCH_INDEX_VERSION` при любой правке построителей `search_text` в [search_index.rs](../../crates/mw-core/src/search_index.rs), функций [`normalize_search` и `index_text`](../../crates/mw-domain/src/search.rs) или нормализации телефонов в [`mw_domain::phone`](../../crates/mw-domain/src/phone.rs). Если меняются ключи фильтров, сортировки или сопоставления записей, поднимите и `SEARCH_INDEX_COMPATIBLE` до новой версии.

При отсутствии версии, несовместимом или более новом индексе `Core::open` ждёт пересчёта. Для совместимого индекса сервер открывается сразу и вызывает `Core::refresh_search_index` в фоне. Каждая порция до 200 записей обрабатывается в отдельной транзакции записи. После остановки или сбоя проверка начнётся сначала, без перезаписи уже готовых строк. При переносе копии SQLite в PostgreSQL дождитесь пересчёта перед копированием.

## Типы и маршруты API

- Описывайте типы API в `mw-core` или `mw-domain` с `Serialize`/`Deserialize`, `ts_rs::TS` и `utoipa::ToSchema`. Не ставьте `#[ts(export)]`.
- У входных типов задавайте `deny_unknown_fields`. В правках различайте отсутствие поля и `null` через [`patch::present` и `patch::nullable`](../../crates/mw-core/src/patch.rs).
- Разбивайте маршруты в [routes/mod.rs](../../crates/mw-api/src/routes/mod.rs) на функции по разделам с `#[inline(never)]`. В отладочной сборке каждый `routes!(…)` в общей цепочке увеличивает кадр стека функции. У главного потока Windows всего 1 МБ стека. Ограничение проверяет [stack.rs](../../crates/mw-api/tests/stack.rs).

## Обновление контракта

[openapi.json](../../crates/mw-api/openapi.json) и [bindings/](../../crates/mw-api/bindings/) генерируются. Вручную их не правьте. После изменения API выполните из корня проекта

```sh
MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1
```

Один поток нужен, потому что [тесты контракта](../../crates/mw-api/tests/contract.rs) используют общие файлы. При обновлении `every_openapi_schema_has_a_typescript_type` может один раз упасть, если проверил привязки до их перегенерации. В этом случае выполните `cargo test -p mw-api --test contract` без `MW_UPDATE_CONTRACT`. Повторный запуск должен пройти.

Проверьте изменения контракта, [типы интерфейса](frontend.md#импорты-и-компоненты) и связанные сквозные сценарии. Включите сгенерированные файлы в тот же коммит, что и код.
