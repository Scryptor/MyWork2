# Интерфейс и сквозные сценарии

[Запуск интерфейса](../development.md#веб-интерфейс) · [Выбор проверок](testing.md#объём-по-изменениям)

## Импорты и компоненты

- В `apps/ui` используйте Svelte 5 только на рунах. Обработчики передавайте через пропсы `on…`.
- В SvelteKit 3 нет `$lib`. Импортируйте через `#lib/...` из `imports` в [package.json](../../apps/ui/package.json). Указывайте расширение `.js` для модулей TypeScript и `.svelte` для компонентов.
- Типы API подключайте только через `import type` из `$api/...`. Псевдоним в [tsconfig.json](../../apps/ui/tsconfig.json) указывает на [`crates/mw-api/bindings/*`](../../crates/mw-api/bindings/). Не дублируйте типы вручную.
- Берите компоненты из [`#lib/ui/...`](../../apps/ui/src/lib/ui/). Новые добавляйте туда же и показывайте в отдельном разделе [витрины `/design`](../../apps/ui/src/routes/design/).
- Пишите тексты по-русски, общие строки храните в [`#lib/i18n/ru.ts`](../../apps/ui/src/lib/i18n/ru.ts). Иконки из `@lucide/svelte` импортируйте по одной.

## Особенности библиотек

- Внутри `$effect` вызывайте `layers.open()` через `untrack`, как в [Combobox](../../apps/ui/src/lib/ui/Combobox.svelte). Верните из эффекта функцию, которая уберёт слой при закрытии.
- Оставляйте TypeScript на 6.0.x, пока установленные версии `svelte-check` и `typescript-eslint` из [package.json](../../apps/ui/package.json) не поддержат TypeScript 7.
- В [Tooltip](../../apps/ui/src/lib/ui/Tooltip.svelte) передавайте `props` из `children(props)` самому элементу, который получает фокус с клавиатуры. Тогда подсказка bits-ui сработает и при наведении, и при переходе клавишей Tab.
- В широкой панели [Sheet](../../apps/ui/src/lib/ui/Sheet.svelte) переводите фокус в первое поле после завершения навигации SvelteKit. До `afterNavigate` оставляйте фокус на самой панели, иначе WebKit теряет каретку.

## Раскладка и оформление

- Для ширины раскладки используйте только `display` из [`#lib/design/prefs.svelte.js`](../../apps/ui/src/lib/design/prefs.svelte.ts) и `:global([data-width=…])`. Запрещены медиазапросы по ширине и `MediaQuery`. Правило проверяет [`no-width-media`](../../apps/ui/src/lib/design/no-width-media.test.ts).
- Цвета, размеры и тени берите из [`src/lib/design/tokens.css`](../../apps/ui/src/lib/design/tokens.css). Литералы цвета вне этого файла запрещены, их проверяет [`no-raw-colors`](../../apps/ui/src/lib/design/no-raw-colors.test.ts). Иконки масштабируются через [base.css](../../apps/ui/src/lib/design/base.css).

## Данные и состояние экрана

- Вызывайте `fetch` только в [`src/lib/api/client.ts`](../../apps/ui/src/lib/api/client.ts). Получайте данные через `#lib/api/*.js`. Для картинок используйте только [`attachmentUrl`](../../apps/ui/src/lib/api/attachments.ts) и адреса `blob:`. Не ставьте прямые ссылки на API.
- Даты API передаются в местном времени без смещения. Обрабатывайте их только через [`#lib/format/date.js`](../../apps/ui/src/lib/format/date.ts). Деньги храните в копейках, используйте только [`#lib/format/money.js`](../../apps/ui/src/lib/format/money.ts) и [`MoneyInput`](../../apps/ui/src/lib/ui/MoneyInput.svelte).
- Сохраняйте вид списка в адресе через `viewToSearch`, как в [списке заказов](../../apps/ui/src/lib/orders/view.ts). Для автосохранения используйте только [`createAutosave`](../../apps/ui/src/lib/orders/autosave.ts).
- На новых экранах используйте общие функции без копирования их кода. [`createEntityEditor`](../../apps/ui/src/lib/app/entity-editor.svelte.ts) ведёт одну очередь изменений для каждой записи. [`createPagedList`](../../apps/ui/src/lib/app/paged-list.svelte.ts) управляет постраничным списком.

## Горячие клавиши

- Горячие клавиши из одной буквы регистрируйте через [`registerHotkey`](../../apps/ui/src/lib/design/hotkeys.svelte.ts). Определяйте буквы по `code`. В полях ввода и при открытых слоях такие клавиши не должны срабатывать.
- Для Ctrl/⌘+Enter в формах диалогов используйте `submitShortcut`. Для действия «Выдать» из панели используйте `registerHotkey` без `allowWithOverlay`.

## Сквозные тесты

Проверяйте сценарии в Chromium и WebKit на настоящем `mw-server` через [`e2e/support/server.mjs`](../../apps/ui/e2e/support/server.mjs). Создавайте данные через API с меткой [`uniq()`](../../apps/ui/e2e/support/api.ts). Ищите элементы по ролям и подписям.

Съёмку проверяйте только в проекте Chromium с поддельной камерой. В WebKit проверяйте запасной путь.

Запускайте оба браузера одной командой `npx playwright test` из `apps/ui` после сборки интерфейса. Одновременные прогоны на одном компьютере занимают одни и те же порты. При занятом порте запуск прервётся. Чтобы найти процесс, выполните `lsof -nP -iTCP:4173 -sTCP:LISTEN`, подставив номер из ошибки. Убедитесь, что процесс больше не нужен, прежде чем его останавливать.

В CI оставленный `test.only` прерывает прогон. При сбое в `test-results` остаются снимок экрана и трасса. Откройте её командой `npx playwright show-trace путь/к/trace.zip`. В CI трасса сохраняет действия, запросы и состояние страницы без покадровой съёмки. Чтобы посмотреть промежуточные кадры, воспроизведите сбой локально.

В [CI](../../.github/workflows/ci.yml) у каждого браузера три параллельных задания. Переменная `MW_E2E_PROJECT` оставляет общие серверы и серверы выбранного браузера. Пример для локального воспроизведения второй части WebKit из `apps/ui` после сборки интерфейса

```sh
MW_E2E_PROJECT=webkit npx playwright test --project=webkit --shard=2/3
```

Снимки и трассы этой части попадут в артефакт `ui-e2e-results-webkit-2`, если они есть. После устранения внешней причины сбоя на том же коммите достаточно повторить упавшее задание. При изменении кода учитывайте [правила выбора проверок](../../AGENTS.md#как-выбирать-проверки).

Если сценарий использует отдельный сервер для приёма заказа и ему нужно отключить предпросмотр, добавьте его порт в `storageState` в [настройках Playwright](../../apps/ui/playwright.config.ts). Playwright посещает каждый адрес из этого списка перед тестом. Сценарии стандартной печати явно задают пустое хранилище.
