# Этап 1. Проверки, на которые опирается остальная работа

> Программа для мастерской не меняется. После этапа зелёный прогон означает, что выполнились все сценарии, на свежей сборке и без случайных сбоев, поэтому исправлениям следующих этапов можно доверять. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- Меняются только тесты, их настройки, `.github/workflows/ci.yml` и описание проверок. Рабочий код `crates/`, `apps/ui/src` и `apps/desktop/src-tauri/src` вне тестов не трогать.
- Этап короткий. Остальные пробелы в тестах и CI собраны в этапе 13.

### 1.1. Забытый test.only и чужой сервер не проходят незамеченными

**Важность:** средняя · **Зависит от:** — · **Находки:** build-scripts-02, x-tests-ui-03, build-scripts-03, x-tests-ui-04

**Где:** `apps/ui/playwright.config.ts:7-17` (`server`), `:43-59` (`defineConfig`, `use`, `webServer`); `.github/workflows/ci.yml:284-296`; `apps/desktop/scripts/release-workflows.test.mjs`; `docs/development/frontend.md`, «Сквозные тесты».

**Что не так.**
- В конфигурации нет `forbidOnly`. Если в файле остался `test.only`, CI выполнит один тест, остальные молча пропустит и останется зелёным.
- Локально `reuseExistingServer: !process.env.CI` берёт любой процесс, который уже отвечает на порту. После прерванного прогона или из соседней копии репозитория это старый `mw-server` со старым интерфейсом. Прогон проходит на чужой сборке.
- Комментарий в `ci.yml` обещает трассы упавших тестов, но запись трасс не включена. Причину редкого сбоя приходится ловить повторными прогонами.

**Решение.** В `defineConfig` добавить `forbidOnly: !!process.env.CI`, в `use` — `trace: 'retain-on-failure'` и `screenshot: 'only-on-failure'`. В `server()` поставить `reuseExistingServer: false` для всех портов. Отдельную переменную для повторного использования не заводить: при занятом порте Playwright сам остановится с понятной ошибкой. Переопределение `reuseExistingServer` у `freshPorts` станет лишним, его убрать, а комментарий оставить по смыслу у `server()`.

Одновременно на одном компьютере теперь возможен только один прогон. Chromium и WebKit запускать одной командой без `--project`, а не двумя параллельными процессами. В «Сквозных тестах» `frontend.md` записать это правило и как найти забытый сервер: `lsof -nP -iTCP:4173 -sTCP:LISTEN`.

Запись трасс замедляет каждый тест. Если в CI задание `ui-e2e` для WebKit приблизится к пределу 45 минут (больше 40), заменить значение на `{ mode: 'retain-on-failure', screenshots: false }`.

- [ ] Тест: `apps/desktop/scripts/release-workflows.test.mjs`, «сквозные тесты запрещают test.only, берут свой сервер и сохраняют трассу» — читает `apps/ui/playwright.config.ts` и требует `forbidOnly: !!process.env.CI`, `trace: 'retain-on-failure'` (или объект с этим режимом), `reuseExistingServer: false` и отсутствие `reuseExistingServer: !process.env.CI`. До исправления падает.
- [ ] Исправление в `apps/ui/playwright.config.ts` и `docs/development/frontend.md`.
- [ ] Проверки: из `apps/desktop` — `node --test scripts/release-workflows.test.mjs`; из `apps/ui` — `npm run check && npx eslint playwright.config.ts && npx prettier --check playwright.config.ts`.
- [ ] Ручная проверка из `apps/ui` после `npm run build`, временные правки не коммитить: с `test.only` в `e2e/app.spec.ts` команда `CI=1 npx playwright test app.spec --project=chromium` завершается ошибкой; при запущенном на 4173 сервере (`node e2e/support/server.mjs --port 4173`) прогон сообщает о занятом порте; у намеренно сломанного теста в `test-results` есть `trace.zip`.
- [ ] Коммит: `Запретить test.only и чужой сервер в сквозных тестах и сохранять трассы сбоев`

**Готово, когда** прогон с `test.only` в CI и прогон при занятом порте завершаются ошибкой, а после сбоя остаётся трасса.

### 1.2. Сквозные сценарии не делят настройки сервера

**Важность:** средняя · **Зависит от:** 1.1 · **Находки:** x-tests-ui-01, x-tests-ui-02

**Где:** `apps/ui/e2e/support/fresh.ts` (`OWN_PORTS`, `ADMIN_PORTS`); `apps/ui/e2e/issue-required.spec.ts:22-92` (`DEFAULT_SET`, `LOCK`, `lock`, `withSetting`); `apps/ui/e2e/settings-documents.spec.ts`; `apps/ui/e2e/settings.spec.ts:244-275` (`settingsSaved`, «Название сервиса»). Образцы: `apps/ui/e2e/reports.spec.ts:26-28`, `apps/ui/e2e/settings-logo.spec.ts:6-8`.

**Что не так.**
- `issue-required.spec.ts` на общем сервере 4174 временно делает гарантию обязательной при выдаче. В это же время `order-handoffs.spec.ts` и `network-intake.spec.ts` выдают там заказы без гарантии и получают 422 `required_for_issue`, хотя ошибки в программе нет. Блокировка через временную папку разводит только тесты самого `issue-required`.
- Реквизиты, ссылки и название сервиса меняются на общем сервере 4173 сразу из Chromium и WebKit. Браузеры затирают значения друг друга, а «возврат прежних» может записать чужой текст.

**Решение.**
- `ADMIN_PORTS.issueRequired: { chromium: 4206, webkit: 4207 }`. `issue-required.spec.ts` перевести на `base.extend({ baseURL })` с `adminOrigin('issueRequired', browserName)`. Удалить `LOCK`, `lock()`, `TOUCH_MS`, `STALE_MS`, `WAIT_MS` и оба `test.setTimeout`. Возврат `DEFAULT_SET` в `finally` оставить: первый тест файла ждёт набор по умолчанию.
- `OWN_PORTS.firmSettings: { chromium: 4208, webkit: 4209 }`. `settings-documents.spec.ts` целиком перевести на `ownOrigin('firmSettings', browserName)`. Тест ««Название сервиса» is saved as it is typed and survives a reload» перенести туда из `settings.spec.ts`. Функцию `settingsSaved` оставить в `settings.spec.ts`, она нужна ещё двум тестам; в перенесённом тесте дождаться PATCH через `page.waitForResponse`.
- Комментарии об общих настройках в обоих файлах привести к новому устройству. `playwright.config.ts` не менять: серверы он поднимает по спискам портов.

Отдельный тест не нужен: доказательство — повторный параллельный прогон. `--repeat-each` не использовать, повторы одного файла делят один порт.

- [ ] Исправление: порты и перевод `issue-required.spec.ts`.
- [ ] Исправление: перевод `settings-documents.spec.ts` и перенос теста.
- [ ] Проверки из `apps/ui`: `npm run check`, `npx eslint e2e`, `npx prettier --check e2e`; `npm run build`, затем по три раза подряд `npx playwright test issue-required network-intake order-handoffs --workers=6` и `npx playwright test settings-documents settings.spec`. Оба набора идут в двух браузерах.
- [ ] Коммит: `Дать сценариям выдачи и реквизитов собственные серверы`

**Готово, когда** оба набора трижды подряд проходят в Chromium и WebKit, а `rg "mw-e2e-issue-required" apps/ui/e2e` ничего не находит.

### 1.3. Тесты портов и VPS входят в полный набор и не мигают

**Важность:** средняя · **Зависит от:** — · **Находки:** x-tests-rust-07, x-ci-docs-03

**Где:** `apps/desktop/src-tauri/src/network/tests/ports.rs:7-45`; `.github/workflows/ci.yml` (новое задание); `docs/development/testing.md:9-16` и «Полный набор»; `docs/server-deploy.md:149-160` («Проверки для разработчика»); `deploy/tests/vps.py`.

**Что не так.**
- Два теста портов берут номер у ОС (`bind(…, 0)`), освобождают его и ждут, что он свободен. Параллельный тест или исходящее соединение успевает занять номер, и прогон случайно падает.
- `deploy/vps/vps.py` и `https.py` встроены в программу и работают с правами администратора на сервере мастерской. Для них есть около двухсот тестов без сети и root, но их не запускает ни CI, ни полный набор из `testing.md`. Ошибка переноса или отката дойдёт до владельца мастерской.

**Решение.**
- В `ports.rs` добавить `async fn spare_listener() -> TcpListener`: перебирает номера из 10000–19999 и возвращает первый, который удалось занять на `127.0.0.1`. Номер — `10_000 + (pid * 97 + счётчик) % 10_000` в `u64`, счётчик — `static AtomicU32`, чтобы параллельные тесты не получили один номер. Диапазон лежит вне временных портов Windows, macOS и Linux и вне `FIRST_PORTS` (20000–29999). Оба теста берут порты только оттуда. Сами проверки не повторять при неудаче, иначе они скроют настоящую ошибку `find_free`.
- В `ci.yml` добавить задание `deploy` на `ubuntu-24.04`: `needs: tested`, то же условие пропуска, `timeout-minutes: 10`. Отдельные шаги из корня: `python3 -I -B deploy/tests/vps.py`, `python3 deploy/tests/windows.py`, `sh deploy/tests/config.sh`, `sh deploy/tests/backup.sh`, `sh deploy/tests/context.sh`. Если тест падает только на Linux, найти причину, а не исключать его.
- `compose.sh` и `postgres.sh` оставить ручными: они собирают образ и сервер. `vps-install.sh`, `vps-backup.sh` и `vps-proxy.sh` отдельно не запускать, это части того же `vps.py`.
- В `testing.md` добавить строку таблицы «`deploy/` и установщик VPS» и подраздел «Развёртывание и установщик VPS» с этими пятью командами в «Полном наборе». Указать там, что нужны Python 3.10 или новее (системный `/usr/bin/python3` на Mac старше) и Docker с Compose: `context.sh` обращается к запущенному Docker. В `server-deploy.md` добавить к проверкам разработчика команду с `vps.py`.

**Не менять:** `find_free` и `port_check` в `apps/desktop/src-tauri/src/network/ports.rs`.

- [ ] Тест: `apps/desktop/scripts/release-workflows.test.mjs`, «CI проверяет сценарии развёртывания» — в шагах задания `deploy` есть все пять команд, условие пропуска совпадает с заданием `rust`. До исправления падает.
- [ ] Исправление: задание CI и документация.
- [ ] Исправление: `spare_listener` и оба теста портов.
- [ ] Проверки: пять команд `deploy/tests` локально; из `apps/desktop` — `node --test scripts/release-workflows.test.mjs`; из `apps/desktop/src-tauri` — `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings` и двадцать раз подряд `cargo test network::tests`.
- [ ] Коммит: `Проверять установщик VPS в CI и убрать случайные сбои тестов портов`

**Готово, когда** задание `deploy` проходит в CI, а двадцать параллельных прогонов `network::tests` не дают ни одного сбоя из-за занятого порта.

## Завершение этапа

- [ ] Проверки этапа целиком: из `apps/ui` — `npm run verify && npm run test:e2e`; из `apps/desktop` — `npm ci --ignore-scripts && node --test scripts/*.test.mjs`; из `apps/desktop/src-tauri` — `cargo test --workspace`; пять команд `deploy/tests`.
- [ ] Прогон CI на ветке: задания `deploy` и `ui-e2e` зелёные, длительность `ui-e2e` в обоих браузерах записана в журнал рядом с прежней.
- [ ] Итог этапа записан в журнал: что проверено, что осталось непроверенным.
