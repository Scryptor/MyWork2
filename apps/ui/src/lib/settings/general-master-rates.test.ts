import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { ServerInfo } from '$api/ServerInfo';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { app } from '#lib/app/context.svelte.js';
import { user } from '#lib/app/fixtures.test-helper.js';
import Page from './GeneralSettingsHarness.test-helper.svelte';
import { clockAt, schedule } from './master-rates.test-helper.js';

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

afterEach(() => {
	cleanup();
	app.reset();
	vi.useRealTimers();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

const start = '2026-12-01T08:00:10';

it.each(['закрытой', 'открытой'])(
	'после смены пояса в общих настройках ставка повторно вступает в силу при %s истории',
	async (state) => {
		clockAt('2026-12-01T04:00:00Z');
		vi.spyOn(Intl, 'supportedValuesOf').mockReturnValue(['Asia/Vladivostok', 'Europe/Samara']);
		let snapshot = schedule('2026-12-01T14:00:00', start, 72);
		let timezone = 'Asia/Vladivostok';
		const settings = () =>
			({
				firm_name: 'Мастерская',
				currency_symbol: '₽',
				timezone,
				master_percent: snapshot.current_percent
			}) as AppSettings;
		const server = () => ({ server_time: snapshot.now }) as ServerInfo;
		app.set({
			// Пока загружалась страница, на другом компьютере уже назначили 72 %.
			settings: { ...settings(), master_percent: 50 },
			server: server(),
			me: user({ permissions: ['settings_manage'] }),
			statuses: [],
			points: []
		});
		serverClock.sync(snapshot.now, timezone);

		// Задерживаем ответ на PATCH. Историю можно открыть, пока настройка ещё сохраняется.
		const release = Promise.withResolvers<void>();
		const writes: unknown[] = [];
		const readRates = vi.fn(() => Response.json(snapshot));
		vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
			const path = new URL(url, location.origin).pathname;
			if (init.method !== 'GET') writes.push([init.method, path, JSON.parse(String(init.body))]);
			if (init.method === 'PATCH' && path === '/api/v1/settings') {
				await release.promise;
				return Response.json(settings());
			}
			if (path === '/api/v1/settings') return Response.json(settings());
			if (path === '/api/v1/master-rates') return readRates();
			if (path === '/api/v1/server-info') return Response.json(server());
			if (path === '/api/v1/orders/next-number') return Response.json({ next: 1 });
			if (path === '/api/v1/statuses' || path === '/api/v1/service-points')
				return Response.json([]);
			throw new Error('Неожиданный запрос ' + path);
		});

		render(Page);
		const value = screen.getByRole('textbox', { name: 'Процент мастера' });
		const dialog = () => within(screen.getByRole('dialog', { name: 'Общая ставка' }));
		const draft = () => dialog().getByRole('textbox', { name: 'Процент' });
		const current = 'Сейчас · 72 %';
		const open = state === 'открытой';
		await vi.advanceTimersByTimeAsync(0);
		expect(value).toHaveValue('72');
		screen.getByRole('combobox', { name: 'Часовой пояс' }).focus();
		await userEvent.keyboard('{Enter}');
		await userEvent.click(screen.getByText('Самара (UTC+04:00)', { selector: '[role="option"]' }));
		try {
			expect(writes).toEqual([['PATCH', '/api/v1/settings', { timezone: 'Europe/Samara' }]]);
			if (open) {
				await fireEvent.click(screen.getByRole('button', { name: 'История ставок' }));
				expect(await dialog().findByText(current)).toBeVisible();
				await fireEvent.input(draft(), { target: { value: '58' } });
			}
			timezone = 'Europe/Samara';
			snapshot = schedule('2026-12-01T08:00:00', start, 72);
		} finally {
			release.resolve();
		}
		await vi.advanceTimersByTimeAsync(0);
		expect(value).toHaveValue('50');
		if (open) {
			expect(dialog().getByText('Запланировано')).toBeVisible();
			expect(dialog().getByText('Сейчас · 50 %')).toBeVisible();
			expect(dialog().queryByText(current)).toBeNull();
			expect(draft()).toHaveValue('58');
		}
		const reads = readRates.mock.calls.length;
		await vi.advanceTimersByTimeAsync(9999);
		expect(readRates).toHaveBeenCalledTimes(reads);
		expect(value).toHaveValue('50');

		snapshot = schedule(start, start, 72);
		await vi.advanceTimersByTimeAsync(1);
		expect(readRates).toHaveBeenCalledTimes(reads + 1);
		expect(value).toHaveValue('72');
		if (open) {
			expect(dialog().getByText(current)).toBeVisible();
			expect(dialog().queryByText('Запланировано')).toBeNull();
			expect(draft()).toHaveValue('58');
		}
		expect(writes).toHaveLength(1);
	}
);
