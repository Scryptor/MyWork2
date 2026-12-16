# План работы с запчастью клиента

> Исполнение по шагам через `superpowers:executing-plans` или `superpowers:subagent-driven-development`. Выполнение отмечается флажками.

**Цель** — различать заказанную и полученную деталь, показывать согласованную оговорку в заказе и акте выдачи.

**Архитектура** — одно поле редактора хранит название вместе с признаком ожидания. В БД имя остаётся в справочном поле. Сервер формирует текст для печати при подготовке акта выдачи.

**Технологии** — Rust, SeaORM, SQLite и PostgreSQL, Svelte 5, Vitest и Playwright. [Согласованный проект](../specs/2026-12-16-client-part-design.md).

## Ограничения

Только новая миграция. Сохранить приём и старый API. Независимые права правки заказа, просмотра склада и изменения настроек. Срок, цена, склад, статус и напоминания остаются прежними. Документы получают текст через данные заказа.

## Особое внимание при проверке

- У старой отметки без названия клиент уже принёс запчасть.
- Переименование в справочнике не превращает ожидание в получение.
- Параллельное изменение названия и этапа требует одного решения.
- При «Без гарантии» и пустом сроке нельзя обещать гарантию на работы.
- Складские списания и оговорка о детали клиента могут быть в одном заказе.

## 1. Сохранение детали

- [x] В `crates/mw-db/tests/schema.rs` проверить обновление старых заказов, в `crates/mw-core/tests/catalog_usage.rs` проверить `client_part_info` при ожидании, получении и очистке, права, повтор, версию, журнал и переименование. При ожидании `assert_eq!(o.client_part, None)`.
- [x] Убедиться в сбое через `cargo test -p mw-core --test catalog_usage client_part` и `cargo test -p mw-db --test schema client_part`.
- [x] Добавить `client_part_pending` с исходным значением false в `crates/mw-db/src/migration/m20261216_000001_client_part.rs`, регистрацию в `migration/mod.rs` и модель в `entity/order.rs`. Обновить создание и импорт в `crates/mw-core/src/orders/create.rs` и `import/write.rs`.
- [x] В `orders/types.rs`, `orders/mod.rs`, `lib.rs`, `orders/update.rs` добавить `ClientPartInfo { name: String, pending: bool }`, в ответе `Option<ClientPartInfo>`, в правке `Option<Option<ClientPartInfo>>`. Совместная передача старого и нового поля недопустима. Сверить описание `null` в `tests/api_types.rs`.
- [x] Повторить тесты на обеих БД и проверить отсутствие лишних записей журнала.

## 2. Условия и печать

- [x] В `crates/mw-core/src/documents.rs` и `tests/settings.rs` проверить оба акта выдачи, обычный приём, безымянную деталь, отсутствие срока, отказ в доступе, настройку, сброс и неизменность `order.warranty` в БД. Получить сбой `cargo test -p mw-core client_part`.
- [x] В `src/settings.rs` добавить строку `client_part_warranty` в настройки и правку с обрезкой пробелов и возвратом стандартной фразы при очистке. В `src/documents.rs` формировать `issue_warranty(order: &Order, settings: &AppSettings) -> String` только для выдачи.
- [x] Повторить тесты и обновить контракт через `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`. Проверить контракт без переменной.

## 3. Карточка, боковая панель и выдача

- [x] В `apps/ui/src/lib/orders/OrderParts.test.ts`, `e2e/order-parts.spec.ts` и `e2e/settings-documents.spec.ts` проверить переходы, сохранение выбора, конфликт, отсутствие складских прав, смешанный заказ, оговорку и изменение настройки. Убедиться в сбое `npm test -- OrderParts.test.ts`.
- [x] В `src/lib/orders/editor.svelte.ts` включить атомарное поле в автосохранение. В `OrderParts.svelte` показать переключатель, необязательный выбор и разрешение конфликта. Подключить редактор и справочник в `OrderPanel.svelte` и `src/routes/(app)/orders/[id]/+page.svelte`.
- [x] В `OrderFields.svelte` и `IssueDialog.svelte` показать пояснение для переданной детали. В `actions.svelte.ts` проверять, что при выдаче не изменились условия по запчасти, в `actions.test.ts` воспроизвести одновременную правку. Добавить поле в `src/routes/(app)/settings/documents/+page.svelte`, русские строки в `src/lib/i18n/ru.ts`. Обновить типизированные фикстуры и повторить тесты.
- [x] Проверить формат, Clippy, сборку и тесты Rust с обеими БД, интерфейс через `npm run verify`, связанные сценарии Chromium и WebKit на свежем сервере, печать и документацию. Сверить состав изменений и сохранить проверенные файлы задачи отдельно от чужих правок.
