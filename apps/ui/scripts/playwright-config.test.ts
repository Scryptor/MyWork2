import { afterEach, expect, test, vi } from 'vitest';

afterEach(() => {
	vi.unstubAllEnvs();
	vi.resetModules();
});

test.each(['1', undefined])(
	'сквозные тесты используют свои серверы и сохраняют причину сбоя (CI=%s)',
	async (ci) => {
		vi.stubEnv('CI', ci);
		const { default: config } = await import('../playwright.config.js');
		if (ci) expect(config.forbidOnly).toBe(true);
		const servers = [config.webServer].flat();
		expect(servers.length).toBeGreaterThan(0);
		for (const server of servers) expect(server?.reuseExistingServer).toBe(false);
		const trace = config.use?.trace;
		expect(typeof trace === 'object' ? trace.mode : trace).toBe('retain-on-failure');
		expect(config.use?.screenshot).toBe('only-on-failure');
	}
);
