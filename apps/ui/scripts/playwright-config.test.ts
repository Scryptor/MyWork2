// @vitest-environment node
import { readFileSync, readdirSync } from 'node:fs';
import { afterEach, expect, test, vi } from 'vitest';
import { ADMIN_PORTS, FRESH_PORTS, OWN_PORTS, RESTART_PORTS } from '../e2e/support/fresh.js';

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

async function config(project?: string, files?: string[]) {
	vi.resetModules();
	vi.stubEnv('MW_E2E_FILES', files && JSON.stringify(files));
	vi.stubEnv('MW_E2E_PROJECT', project);
	return (await import('../playwright.config.js')).default;
}

const dedicated = [
	...Object.values(ADMIN_PORTS),
	...Object.values(FRESH_PORTS),
	...Object.values(OWN_PORTS)
];
const browsers = ['chromium', 'webkit'] as const;

test('порты всех баз различаются между файлами, движками и перезапускаемыми серверами', () => {
	const ports = [4173, 4174, ...[...dedicated, RESTART_PORTS].flatMap((p) => Object.values(p))];
	expect(new Set(ports).size).toBe(ports.length);
});

test.each(browsers)(
	'в задании %s работают только общие серверы и серверы этого браузера',
	async (browser) => {
		const { webServer, projects } = await config(browser);
		const servers = [webServer].flat().map((s) => Number(new URL(s!.url!).port));
		expect(servers.sort()).toEqual([4173, 4174, ...dedicated.map((p) => p[browser])].sort());
		expect(projects?.map((p) => p.name)).toEqual([browser]);
	}
);

test('без фильтра доступны оба браузера и все серверы, хранилище по умолчанию пустое', async () => {
	const { webServer, projects, globalSetup } = await config();
	expect([webServer].flat()).toHaveLength(2 + 2 * dedicated.length);
	expect(projects?.map((p) => p.name)).toEqual(browsers);
	expect(projects?.every((p) => !p.use?.storageState)).toBe(true);
	expect(globalSetup).toBeTruthy();
});

async function selection(files: string[], browser?: string) {
	const { webServer, globalSetup, testMatch } = await config(browser, files);
	return {
		ports: [webServer]
			.flat()
			.map((s) => Number(new URL(s!.url!).port))
			.sort(),
		globalSetup,
		testMatch
	};
}

test('при выборе кассы готовим только её базу, без сборки импорта', async () => {
	const { ports, globalSetup, testMatch } = await selection(['cash.spec.ts'], 'webkit');
	expect(ports).toEqual([ADMIN_PORTS.cash.webkit]);
	expect(globalSetup).toBeUndefined();
	expect(testMatch).toEqual(['**/cash.spec.ts']);
});

test.each(browsers)(
	'у каждой группы редактора свой сервер, база с правами нужна только основной группе (%s)',
	async (browser) => {
		for (const [file, expected] of [
			['template-editor.spec.ts', [4174, OWN_PORTS.templates[browser]]],
			['template-movement.spec.ts', [OWN_PORTS.templateMovement[browser]]],
			['template-input.spec.ts', [OWN_PORTS.templateInput[browser]]]
		] as const) {
			const { ports, globalSetup, testMatch } = await selection([file], browser);
			expect(ports, file).toEqual(expected);
			expect(testMatch, file).toEqual(['**/' + file]);
			expect(globalSetup, file).toBeUndefined();
		}
	}
);

test('для смешанного набора доступны общие серверы, отдельные и фикстура импорта', async () => {
	const { ports, globalSetup } = await selection([
		'import.spec.ts',
		'template-editor.spec.ts',
		'orders.spec.ts'
	]);
	expect(ports).toEqual(
		[
			4173,
			4174,
			...Object.values(FRESH_PORTS.import),
			...Object.values(FRESH_PORTS.importWithAdmin),
			...Object.values(OWN_PORTS.templates)
		].sort()
	);
	expect(globalSetup).toBeTruthy();
});

test('каждая прямая ссылка на сервер из выбранного файла обеспечена в обоих движках', async () => {
	const origins = { ...FRESH_PORTS, ...ADMIN_PORTS, ...OWN_PORTS };
	for (const file of readdirSync('e2e').filter((f) => f.endsWith('.spec.ts'))) {
		const source = readFileSync('e2e/' + file, 'utf8');
		const used = [...source.matchAll(/(?:(?:fresh|admin|own)Origin|templateTest)\('([a-zA-Z]+)'/g)];
		if (!used.length && !source.includes(':4174')) continue;
		const { ports } = await selection([file]);
		for (const match of used) {
			const key = match[1] as keyof typeof origins;
			expect(ports, file).toEqual(expect.arrayContaining(Object.values(origins[key])));
		}
		if (source.includes(':4174')) expect(ports, file).toContain(4174);
	}
});

test.each([[], ['../cash.spec.ts'], ['*.spec.ts'], ['missing.spec.ts']])(
	'случайно пустая или неверная выборка не даёт ложного успеха',
	async (...files: string[]) => {
		await expect(config('chromium', files)).rejects.toThrow(/MW_E2E_FILES/);
	}
);
