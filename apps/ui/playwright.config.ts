import { existsSync } from 'node:fs';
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
function selectedFiles(raw?: string): string[] | undefined {
	if (raw === undefined) return;
	const files: unknown = JSON.parse(raw);
	if (
		!Array.isArray(files) ||
		!files.length ||
		!files.every(
			(f) =>
				typeof f === 'string' &&
				/^[a-z0-9-]+\.spec\.ts$/.test(f) &&
				existsSync(new URL('e2e/' + f, import.meta.url))
		)
	) {
		throw new Error('Неверный или пустой список MW_E2E_FILES');
	}
	return files;
}

const files = selectedFiles(process.env.MW_E2E_FILES);
const project = selectedProject(process.env.MW_E2E_PROJECT);
const screenshots = process.env.MW_E2E_LAYOUT_SCREENSHOTS;

// Отдельные базы нельзя делить между движками. У нескольких сценариев
// помимо собственной базы есть проверки на общих серверах (4173 и 4174).
const uses = {
	setup: ['setup'],
	import: ['import'],
	importWithAdmin: ['import'],
	phoneCountries: ['phone-countries'],
	firmSettings: ['settings-documents'],
	sidebar: ['sidebar'],
	partnerOrder: ['partner-order'],
	masterRates: ['master-rates'],
	logo: ['settings-logo'],
	templates: ['template-editor'],
	templateMovement: ['template-movement'],
	templateInput: ['template-input'],
	backups: ['backups'],
	stockMap: ['stock-map'],
	labels: ['labels'],
	settingsReadonly: ['settings-readonly'],
	diagnostics: ['diagnostics'],
	issueRequired: ['issue-required'],
	cash: ['cash'],
	mobile: ['mobile-login', 'mobile-photos'],
	login: ['login'],
	reports: ['reports'],
	assignments: ['assignments']
} satisfies Record<
	keyof typeof FRESH_PORTS | keyof typeof OWN_PORTS | keyof typeof ADMIN_PORTS,
	string[]
>;
const admin = [
	'context-menus',
	'bulk-print',
	'diagnostic-network',
	'layout',
	'network-intake',
	'network-wizard',
	'order-handoffs',
	'order-master',
	'order-parts',
	'order-payments',
	'settings-roles',
	'settings-users',
	'settings',
	'stock-copy',
	'stock-load',
	'stock',
	'template-editor'
];
const names = files?.map((f) => f.replace(/\.spec\.ts$/, ''));
const needs = (specs: string[]) => !names || names.some((name) => specs.includes(name));
const dedicated = new Set(Object.values(uses).flat());
const open = !names || names.some((name) => !dedicated.has(name) || name === 'sidebar');

const portsOf = (kinds: Record<string, Record<Browser, number>>) =>
	Object.entries(kinds)
		.filter(([key]) => needs(uses[key as keyof typeof uses]))
		.flatMap(([, ports]) => (project ? [ports[project]] : Object.values(ports)));
const freshWithAdmin: number[] = Object.values(FRESH_PORTS.importWithAdmin);

export default defineConfig({
	testDir: 'e2e',
	testMatch: files?.map((file) => '**/' + file),
	forbidOnly: !!process.env.CI,
	metadata: {
		layoutScreenshots: screenshots === '1' || (!process.env.CI && screenshots !== '0')
	},
	// Builds `make_fixture` once, before the tests (the import tests run it).
	globalSetup: needs(uses.import) ? './e2e/support/global-setup.ts' : undefined,
	use: {
		baseURL: 'http://127.0.0.1:4173',
		// В CI экономим место на промежуточных кадрах. Снимок при ошибке сохраняем отдельно.
		trace: process.env.CI ? { mode: 'retain-on-failure', screenshots: false } : 'retain-on-failure',
		screenshot: 'only-on-failure'
	},
	webServer: [
		...(open ? [server(4173)] : []),
		...(needs(admin) ? [server(4174, ' --admin')] : []),
		...portsOf(FRESH_PORTS).map((port) =>
			server(port, freshWithAdmin.includes(port) ? ' --fresh --admin' : ' --fresh')
		),
		...portsOf(OWN_PORTS).map((port) => server(port)),
		...portsOf(ADMIN_PORTS).map((port) => server(port, ' --admin'))
	],
	projects: [
		{
			name: 'chromium',
			use: {
				...devices['Desktop Chrome'],
				launchOptions: {
					args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream']
				}
			}
		},
		{ name: 'webkit', use: { ...devices['Desktop Safari'] } }
	].filter((entry) => !project || entry.name === project)
});
