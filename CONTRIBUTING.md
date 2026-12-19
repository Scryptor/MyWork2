# Участие в разработке

1. Опишите задачу в [GitHub Issues](https://github.com/Scryptor/MyWork2/issues).
2. Создайте ветку от `main` под эту задачу.
3. До коммита проверьте затронутые компоненты и связи между ними. Выберите [проверки по изменениям](docs/development/testing.md#объём-по-изменениям) и [учтите уже полученные результаты](AGENTS.md#как-выбирать-проверки). Для документации и встроенных заметок действуют [отдельные правила](AGENTS.md#объём-по-изменениям).
4. Откройте pull request в [Scryptor/MyWork2](https://github.com/Scryptor/MyWork2).

[Правила работы с кодом](AGENTS.md#разработка) · [Запуск и сборка](docs/development.md)

## Интерфейс

Нужен Node ≥ 22.17.

```bash
cd apps/ui
npm ci
npx playwright install chromium webkit   # один раз, для сквозных тестов
npm run dev                              # http://localhost:5173 (витрина — /design)
```

Для работы с настоящими данными в соседнем терминале запустите сервер: `cargo run -p mw-server -- serve`.
Vite проксирует `/api` на `MW_API_URL` (по умолчанию http://127.0.0.1:8080).

- `npm run verify` — svelte-check, Prettier, ESLint, Vitest, сборка и проверка лицензий;
- `npm run test:e2e` — сквозные тесты Playwright (Chromium и WebKit) на настоящем `mw-server`: собирает интерфейс и запускает два сервера через `e2e/support/server.mjs` (нужен Rust). Проект chromium запускается с флагами поддельной камеры (`--use-fake-device-for-media-stream`, `--use-fake-ui-for-media-stream`), поэтому снимок с камеры проверяется только в нём; в WebKit проверяется запасной путь.
