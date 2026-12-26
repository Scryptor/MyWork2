# План реализации правки клиента и выбора оплаты

> Для исполнения по шагам используйте `superpowers:executing-plans` или `superpowers:subagent-driven-development`. Отмечайте выполненные шаги флажками.

**Цель** — исправлять данные существующего клиента во время приёма и исключить случайный приём наличных при выдаче.

**Архитектура** — модальное окно приёма использует редактор и поля справочника. Оба окна выдачи хранят способ отдельно от суммы. Пустое значение существует только в интерфейсе.

**Технологии** — Svelte 5, TypeScript, Vitest, Playwright.

**Спецификация** — [Правка клиента при приёме и выбор способа оплаты при выдаче](../specs/2026-12-26-intake-issue-design.md).

## Общие ограничения

Все пути ниже указаны от `apps/ui`. Сохраняем контракт API, права и правила расчёта. Используем русские строки из `src/lib/i18n/ru.ts`, действующие компоненты и сочетания клавиш. Проверяем на одноразовых данных.

## Особое внимание при проверке

1. Сотрудник только с правом приёма видит клиента без кнопки редактирования.
2. При ошибке сохранения имени или телефона окно остаётся открытым.
3. Правка из приёма, открытого поверх справочника, не меняет чужие поля и не создаёт второй заказ.
4. Выбор способа не переносится в следующую выдачу. Без платежа способ в запрос не попадает.
5. Группа с разными способами и отложенным решением сохраняет каждый способ только у его заказа.

---

### 1. Клиент при приёме

- [x] В `src/lib/intake/ClientStep.test.ts` проверить права, сохранение, ошибку и неизменный `expect(payload()).toEqual({ existing: 13 })`. В `e2e/intake.spec.ts` проверить замену фамилии и телефона, возврат к заполненному заказу и прежний `client_id`.
- [x] Запустить `npm test -- src/lib/intake/ClientStep.test.ts`. До правки нет кнопки редактирования.
- [x] В `src/lib/intake/ClientStep.svelte` открывать `src/lib/intake/IntakeClientDialog.svelte` для выбранного `Client`. Передавать `sources: string[]`, `defaultCountry?: string`, `onchanged: (client: Client) => void` и `onclose: () => void`. Использовать `createClientEditor`, `ClientFields`, `SaveIndicator`, ожидать `flush()` и защищать от закрытия при ошибке.
- [x] В `src/lib/clients/ClientFields.svelte` развести идентификаторы разных экземпляров. Проверить возврат из приёма в открытую карточку справочника в `e2e/clients.spec.ts`.
- [x] Проверить `npm test -- src/lib/intake/ClientStep.test.ts src/lib/intake/IntakeSheet.test.ts src/lib/clients/ClientFields.test.ts src/lib/clients/editor.test.ts`.

### 2. Выдача одного заказа

- [x] В `src/lib/orders/IssueDialog.test.ts` проверить отсутствие выбора, `expect(onissue).not.toHaveBeenCalled()` после Ctrl/⌘+Enter, обе кнопки, повторное открытие, частичный платёж и отсутствие оплаты. Запустить `npm test -- src/lib/orders/IssueDialog.test.ts`, убедиться в падении из-за наличных по умолчанию.
- [x] В `src/lib/orders/IssueDialog.svelte` и `IssuePayment.svelte` использовать `method: PaymentMethod | null`, сбрасывать при открытии и блокировать отправку при `collecting && !method`. В `src/lib/ui/SegmentedControl.svelte` разрешить пустое значение и использовать существующую подсказку «Выберите способ оплаты».
- [x] В сценариях с платежом явно выбрать способ до выдачи. Проверить передачу способа в `e2e/order-payments.spec.ts` и повторить тесты окна.

### 3. Массовая выдача

- [x] В `src/lib/orders/BulkIssuedDateDialog.test.ts` и `e2e/bulk.spec.ts` проверить блокировку обеих кнопок и клавиш до выбора для каждого принимаемого платежа, отсутствие блокировки для пропущенных строк и `payment_method: 'transfer'` у второй операции. Запустить `npm test -- src/lib/orders/BulkIssuedDateDialog.test.ts` и увидеть начальный сбой.
- [x] В `src/lib/orders/BulkIssuedDateDialog.svelte` хранить `method: PaymentMethod | null` отдельно для каждой строки, проверять способ в готовых строках, сохранить расчёт итогов. В `src/lib/ui/PaymentFields.svelte` передавать подсказку при пустом выборе.
- [x] Повторить тесты массовой выдачи и `src/lib/orders/PaymentDialog.test.ts`. Проверить, что предоплаты и отдельные платежи сохранили прежний выбор.

### 4. Общая проверка и сохранение

- [x] Выполнить `npm run check`, `npx prettier --check` и `npx eslint` по изменённым файлам, `npm run build`. Требуется успешное завершение каждой команды.
- [x] На текущей сборке `mw-server` выполнить `npx playwright test` с фильтром связанных сценариев приёма, справочника и выдачи в Chromium и WebKit. Проверить `git diff --check` и сохранить изменения в локальной ветке.
