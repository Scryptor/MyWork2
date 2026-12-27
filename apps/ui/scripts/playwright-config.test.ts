import { afterEach, expect, test, vi } from 'vitest';
import { ADMIN_PORTS, FRESH_PORTS, OWN_PORTS } from '../e2e/support/fresh.js';

afterEach(() => {
	vi.unstubAllEnvs();
	vi.resetModules();
});

test.each(['1', undefined])(
	'сквозные тесты используют свои серверы и сохраняют причину сбоя (CI=%s)',
	async (ci) => {
		vi.stubEnv('CI', ci);
		vi.stubEnv('MW_E2E_LAYOUT_SCREENSHOTS', undefined);
		const { default: config } = await import('../playwright.config.js');
		if (ci) expect(config.forbidOnly).toBe(true);
		const servers = [config.webServer].flat();
		expect(servers.length).toBeGreaterThan(0);
		for (const server of servers) expect(server?.reuseExistingServer).toBe(false);
		if (ci) {
			expect(config.use?.trace).toMatchObject({ mode: 'retain-on-failure', screenshots: false });
		} else {
			expect(config.use?.trace).toBe('retain-on-failure');
		}
		expect(config.use?.screenshot).toBe('only-on-failure');
		expect(config.metadata?.layoutScreenshots).toBe(!ci);
	}
);

test.each([
	['1', '', false],
	['1', '1', true],
	[undefined, '0', false]
] as const)(
	'набор снимков вёрстки при CI=%s и MW_E2E_LAYOUT_SCREENSHOTS=%s',
	async (ci, flag, expected) => {
		vi.stubEnv('CI', ci);
		vi.stubEnv('MW_E2E_LAYOUT_SCREENSHOTS', flag);
		const { default: config } = await import('../playwright.config.js');
		expect(config.metadata?.layoutScreenshots).toBe(expected);
		expect(config.use?.screenshot).toBe('only-on-failure');
	}
);

async function config(project?: string) {
	vi.stubEnv('MW_E2E_PROJECT', project);
	return (await import('../playwright.config.js')).default;
}

const dedicated = [
	...Object.values(ADMIN_PORTS),
	...Object.values(FRESH_PORTS),
	...Object.values(OWN_PORTS)
];
const browsers = ['chromium', 'webkit'] as const;

test.each(browsers)(
	'в задании %s работают только общие серверы и серверы этого браузера',
	async (browser) => {
		const { webServer, projects } = await config(browser);
		const servers = [webServer].flat().map((s) => Number(new URL(s!.url!).port));
		expect(servers.sort()).toEqual([4173, 4174, ...dedicated.map((p) => p[browser])].sort());
		expect(projects?.map((p) => p.name)).toEqual([browser]);
	}
);

test('локально доступны оба браузера, настройка печати задана только для адресов приёмки', async () => {
	const { webServer, projects } = await config();
	expect([webServer].flat()).toHaveLength(2 + 2 * dedicated.length);
	expect(projects?.map((p) => p.name)).toEqual(browsers);
	for (const browser of browsers) {
		const state = projects?.find((p) => p.name === browser)?.use?.storageState;
		if (!state || typeof state === 'string') throw new Error('Нет настроек печати');
		const ports = [
			4173,
			4174,
			OWN_PORTS.partnerOrder[browser],
			OWN_PORTS.phoneCountries[browser],
			ADMIN_PORTS.mobile[browser]
		];
		expect(state.origins.map((o) => Number(new URL(o.origin).port)).sort()).toEqual(ports.sort());
		for (const origin of state.origins) {
			const item = origin.localStorage.find((entry) => entry.name === 'mw.print');
			expect(JSON.parse(item!.value)).toEqual({ v: 1, onIntake: { act: false, sticker: false } });
		}
	}
});
