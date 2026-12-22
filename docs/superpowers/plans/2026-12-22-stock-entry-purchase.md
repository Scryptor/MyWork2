# Закупка при создании позиции

> Для выполнения используйте superpowers:executing-plans.

**Цель** — добавить опциональную оплату в форму создания запчасти.
**Архитектура** — расширить StockEntryCommand, разделить применение остатка и запись операции. Начальный остаток уже записан через insert_item.
**Стек** — Rust, SeaORM, Svelte 5, Tauri.
**Проект** — [Оплаченная закупка](../specs/2026-12-22-stock-entry-purchase-design.md).

## Ограничения

Одна транзакция, Money, обе СУБД, без миграций. По просьбе пользователя интерфейсные тесты не запускать.

## Особое внимание

Повтор после обрыва, права кассы, точка ячейки, отмена закупки, сброс в серии.

### Task 1: Команда создания с оплатой

- [x] В crates/mw-core/tests/stock_entry.rs и crates/mw-api/tests/stock_catalog.rs проверить одну закупку двух штук, откат при отказе, повтор, отмену и совместимость.
- [x] Запустить новые тесты до реализации. Ожидается отказ на неизвестном поле purchase.
- [x] В crates/mw-core/src/stock/entry.rs добавить purchase с payment и note. В operations/mod.rs использовать общую запись закупки без повторного зачисления товара. Сохранить отпечаток заявок без платежа.
- [x] В crates/mw-api/src/dto.rs и routes/meta.rs добавить stock_entry_purchase. Выполнить MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1.
- [x] Проверить stock_entry, stock_operations, stock_catalog, contract и server_info на одноразовых данных.

### Task 2: Форма добавления

- [x] В apps/ui/src/lib/stock/StockAddDialog.test.ts зафиксировать расчёт и сброс оплаты. В entry-write.svelte.test.ts проверить повтор и защиту старого сервера.
- [x] В StockAddDialog.svelte добавить галочку, сумму, метод, примечание и проверку перед отправкой. В entry-write.svelte.ts исключить потерю платежа при старом API.
- [x] Проверить npm run check, форматирование, ESLint изменённых файлов и сборку вместе с выгрузкой Excel.

Проверки типов, линтеров, сборки и целевые тесты Rust прошли на macOS. Сценарии интерфейса добавлены без запуска.
