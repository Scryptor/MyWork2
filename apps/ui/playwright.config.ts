import { defineConfig, devices } from '@playwright/test';
import { ADMIN_PORTS, FRESH_PORTS, OWN_PORTS } from './e2e/support/fresh';

// Real mw-server instances serve the built UI and the API from one origin each:
// 4173 runs without sign-in (open mode), 4174 has an administrator; both are set up already.
// The fresh ones (e2e/support/fresh.ts) start with a new base each time: the first run and the import.
const server = (port: number, extra = '') => ({
	command: `node e2e/support/server.mjs --port ${port}${extra}`,
	url: `http://127.0.0.1:${port}/api/v1/server-info`,
	// Чужой процесс на этом порту может обслуживать другую сборку или уже заполненную базу.
	reuseExistingServer: false,
	// The first start includes a cold `cargo build`.
	timeout: 300_000,
	// SIGTERM lets server.mjs stop mw-server and remove its temporary data folder.
	gracefulShutdown: { signal: 'SIGTERM' as const, timeout: 10_000 },
	stdout: 'ignore' as const,
	stderr: 'pipe' as const
});

// В отдельном задании CI серверы второго браузера не используются.
type Browser = 'chromium' | 'webkit';
function selectedProject(value?: string): Browser | undefined {
	if (value === undefined || value === 'chromium' || value === 'webkit') return value;
	throw new Error(`Неизвестный браузер MW_E2E_PROJECT: ${value}`);
}
const project = selectedProject(process.env.MW_E2E_PROJECT);
const screenshots = process.env.MW_E2E_LAYOUT_SCREENSHOTS;
const portsOf = (kinds: Record<string, Record<Browser, number>>) =>
	Object.values(kinds).flatMap((ports) => (project ? [ports[project]] : Object.values(ports)));
const freshPorts = portsOf(FRESH_PORTS);
const freshWithAdmin: number[] = Object.values(FRESH_PORTS.importWithAdmin);
// Set up, in open mode, one per spec and engine (e2e/support/fresh.ts): the firm's own state, such as the logo.
const ownPorts = portsOf(OWN_PORTS);
// With an administrator, one per spec and engine: the sign-in limiter is theirs alone.
const adminPorts = portsOf(ADMIN_PORTS);

// Предпросмотр после приёма закроет заказ в сценариях, где печать не проверяется.
// Для выдачи способ печати явно выбирают в каждом сценарии.
const printOff = JSON.stringify({
	v: 1,
	onIntake: { act: false, sticker: false }
});
// Playwright открывает каждый адрес при создании каждого контекста.
// Убираем предпросмотр только там, где сценарии принимают заказ через форму.
const storageState = (browser: Browser) => ({
	cookies: [],
	origins: [
		4173,
		4174,
		OWN_PORTS.partnerOrder[browser],
		OWN_PORTS.phoneCountries[browser],
		ADMIN_PORTS.mobile[browser]
	].map((port) => ({
		origin: `http://127.0.0.1:${port}`,
		localStorage: [{ name: 'mw.print', value: printOff }]
	}))
});

export default defineConfig({
	testDir: 'e2e',
	forbidOnly: !!process.env.CI,
	metadata: {
		layoutScreenshots: screenshots === '1' || (!process.env.CI && screenshots !== '0')
	},
	// Builds `make_fixture` once, before the tests (the import tests run it).
	globalSetup: './e2e/support/global-setup.ts',
	use: {
		baseURL: 'http://127.0.0.1:4173',
		// В CI экономим место на промежуточных кадрах. Снимок при ошибке сохраняем отдельно.
		trace: process.env.CI ? { mode: 'retain-on-failure', screenshots: false } : 'retain-on-failure',
		screenshot: 'only-on-failure'
	},
	webServer: [
		server(4173),
		server(4174, ' --admin'),
		...freshPorts.map((port) =>
			server(port, freshWithAdmin.includes(port) ? ' --fresh --admin' : ' --fresh')
		),
		...ownPorts.map((port) => server(port)),
		...adminPorts.map((port) => server(port, ' --admin'))
	],
	projects: [
		{
			name: 'chromium',
			use: {
				...devices['Desktop Chrome'],
				storageState: storageState('chromium'),
				launchOptions: {
					args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream']
				}
			}
		},
		{ name: 'webkit', use: { ...devices['Desktop Safari'], storageState: storageState('webkit') } }
	].filter((entry) => !project || entry.name === project)
});
