# Приём и журнал без AbortSignal.any. План реализации

> Выполнять по шагам через superpowers:executing-plans.

**Цель** — сохранить приём нескольких устройств и чтение журнала в браузере без `AbortSignal.any`.

**Архитектура** — форма освобождает список через `dispose()`. Журнал ограничивает каждое чтение собственным таймером с отменой от родительского сигнала.

**Стек** — Svelte 5, TypeScript, Vitest и Playwright.

**Проект** — [Приём и журнал без AbortSignal.any](../specs/2026-12-25-abort-compatibility-design.md).

## Ограничения

Пути относительно `apps/ui`. Без новых зависимостей, правок сервера и глобальных подмен в программе. Сквозные проверки на одноразовых данных.

## На что обратить внимание

- Черновик второго устройства после перезагрузки должен открыться с тем же клиентом.
- Запоздалая история другого клиента должна остаться скрытой.
- Закрытие формы должно отменять и дозагрузку.
- Поздний ответ архива не должен изменить готовый отчёт.
- Смена сеанса или отказ в доступе должны исключать чужие подробности.

### Task 1 — История клиента

- [x] В `src/lib/intake/IntakeAside.test.ts` проверить отмену, смену клиента и поздний ответ. В `e2e/intake.spec.ts` проверить повторное открытие после «Ещё устройство» без `AbortSignal.any` и ровно два заказа.
- [x] Запустить `npx vitest run src/lib/intake/IntakeAside.test.ts` и воспроизвести ошибку отсутствующего метода.
- [x] В `src/lib/intake/IntakeAside.svelte` передать сигнал списка в `listOrders`, вызвать `load({})` и вернуть очистку конкретного списка из эффекта.
- [x] Проверить `npx vitest run src/lib/intake/IntakeAside.test.ts src/lib/intake/IntakeSheet.test.ts src/lib/app/paged-list.test.ts`.

### Task 2 — Журнал поддержки

- [x] В `src/lib/support/SupportJournal.test.ts` проверить чтение архива и подробностей без статических методов, отмену и сроки 35 000 и 4 500 мс.
- [x] Запустить `npx vitest run src/lib/support/SupportJournal.test.ts` и проверить, что старый код не загружает данные.
- [x] В `src/lib/support/read-timeout.ts` добавить `withReadTimeout<T>(parent: AbortSignal, ms: number, read: (signal: AbortSignal) => Promise<T>): Promise<T>` с очисткой в `finally`. Применить в `SupportJournal.svelte` и `details.ts`. Прерывать ожидание команды Tauri даже без ответа. У HTTP сохранить обработку кода отказа.
- [x] Выполнить `npx vitest run src/lib/support`, включая проверки 401 и 403.

### Task 3 — Проверка вместе

- [x] Проверить типы через `npm run check`, форматирование и ESLint изменённых файлов, собрать через `npm run build`.
- [x] Запустить связанные сценарии `npx playwright test` в Chromium и WebKit на свежем `mw-server`. Проверить отсутствие вызовов в сборке, ссылки и `git diff --check`.
