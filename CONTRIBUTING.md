# Участие в разработке

1. Заведите issue с описанием задачи: https://github.com/Scryptor/MyWork2/issues.
2. Создайте ветку от `main` под эту задачу.
3. Откройте pull request в https://github.com/Scryptor/MyWork2: для изменений программы, сборки или тестов должны пройти fmt, clippy и тесты, для интерфейса — `npm run verify` и `npm run test:e2e`. Для правок только документации, TODO и иллюстраций проверьте текст, ссылки и изображения, как описано в [правилах проекта](AGENTS.md).
4. Правила работы с кодом описаны в [AGENTS.md](AGENTS.md).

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
