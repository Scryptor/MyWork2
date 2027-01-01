import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockIPC } from '@tauri-apps/api/mocks';
import type { AppSettings } from '$api/AppSettings';
import type { ServerInfo } from '$api/ServerInfo';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { formatMoney } from '#lib/format/money.js';
import { POINTS, STATUSES, user } from './fixtures.test-helper.js';
import { POINT_KEY, app, readCatalogs, type AppData } from './context.svelte.js';
import { currentOrderCount, summary, SUMMARY_GAP_MS } from './summary.svelte.js';
import { quickFilterItems } from '#lib/orders/view.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import {
	cashNoticeRecipient,
	createCashNoticeCheck,
	showLegacyCashNotice
} from './cash-review-notice.js';

const SERVER: ServerInfo = {
	stock_operations: true,
	stock_catalog: true,
	warranty_refund: true,
	stock_entry_purchase: true,
	thermal_labels: false,
	cash_ledger: true,
	cash_opening: true,
	legacy_cash_review: true,
	status_visibility: true,
	serial_kind: true,
	firm_link_icons: true,
	vps_id: null,
	app: 'mw',
	version: '0.1.0',
	api_version: 1,
	auth_required: true,
	has_users: true,
	setup_required: false,
	server_time: '2026-11-15T10:24:00'
};
const SETTINGS = { ready_stale_days: 30, default_warranty: '30 дней' } as AppSettings;

const data = (over: Partial<AppData> = {}): AppData => ({
	server: SERVER,
	me: user(),
	statuses: STATUSES,
	points: POINTS,
	settings: SETTINGS,
	...over
});

afterEach(() => {
	vi.unstubAllGlobals();
	localStorage.clear();
});

describe('уведомление о сверке кассы', () => {
	const manager = user({ permissions: ['cash_view', 'cash_manage'] });
	const pending = {
		import_id: 1,
		imported_at: '2026-12-09T12:00:00',
		points: [{ pending: false }, { pending: true }]
	};
	const check = (open = vi.fn(), signal = new AbortController().signal) =>
		showLegacyCashNotice(cashNoticeRecipient(), signal, open);

	afterEach(() => {
		toast.clear();
		app.reset();
		leaveDesktop();
	});

	it('откладывает проверку до выхода из отчёта импорта, а в кассе оставляет её самой странице', () => {
		const checkAfterImport = createCashNoticeCheck();
		expect(checkAfterImport('1', 'import')).toBe(false);
		expect(checkAfterImport('1', 'other')).toBe(true);
		expect(checkAfterImport('1', 'import')).toBe(false);
		expect(checkAfterImport('1', 'other')).toBe(false);

		const checkAfterCash = createCashNoticeCheck();
		expect(checkAfterCash('1', 'import')).toBe(false);
		expect(checkAfterCash('1', 'cash')).toBe(false);
		expect(checkAfterCash('1', 'other')).toBe(false);
		expect(checkAfterCash('2', 'other')).toBe(true);
	});

	it('не запрашивает сверку у старого сервера и без каждого из двух прав', async () => {
		const fetch = vi.fn();
		vi.stubGlobal('fetch', fetch);
		const old = { ...SERVER };
		Reflect.deleteProperty(old, 'legacy_cash_review');
		app.set(data({ server: old, me: manager }));
		await check();
		for (const permission of manager.permissions) {
			app.set(data({ me: user({ permissions: [permission] }) }));
			await check();
		}
		expect(fetch).not.toHaveBeenCalled();
	});

	it('открывает все точки только при наличии несверенной точки и не повторяется после входа', async () => {
		app.set(data({ me: manager }));
		const open = vi.fn();
		const fetch = vi
			.fn()
			.mockResolvedValueOnce(Response.json({ ...pending, points: [{ pending: false }] }))
			.mockImplementation(async () => Response.json(pending));
		vi.stubGlobal('fetch', fetch);
		await check(open);
		expect(toast.items).toHaveLength(0);
		const controller = new AbortController();
		await check(open, controller.signal);
		expect(fetch.mock.calls[1]?.[0]).toBe('/api/v1/cash/legacy-review?limit=1');
		expect(toast.items).toHaveLength(1);
		expect(toast.items[0]?.message).toContain('MyWork 2');
		await toast.items[0]?.action?.run();
		expect(open).toHaveBeenCalledWith('cash?p=all');
		controller.abort();
		app.reset();
		app.set(data({ me: manager }));
		await check(open);
		expect(toast.items).toHaveLength(0);
	});

	it('разделяет уведомления разных сотрудников, серверов и переносов в один день', async () => {
		let address = 'first.example';
		let imported_at = pending.imported_at;
		mockIPC(() => ({ mode: 'client', address }));
		vi.stubGlobal('fetch', async () => Response.json({ ...pending, imported_at }));
		for (const [user_id, host, time] of [
			[1, 'first.example', '12:00'],
			[2, 'first.example', '12:00'],
			[1, 'second.example', '12:00'],
			[1, 'first.example', '13:00']
		] as const) {
			address = host;
			imported_at = '2026-12-09T' + time + ':00';
			app.set(data({ me: { ...manager, user_id } }));
			await check();
			expect(toast.items).toHaveLength(1);
			toast.clear();
		}
	});

	it('не показывает запоздавший ответ после выхода и не помечает его просмотренным', async () => {
		const response = Promise.withResolvers<Response>();
		vi.stubGlobal(
			'fetch',
			vi
				.fn()
				.mockReturnValueOnce(response.promise)
				.mockImplementation(async () => Response.json(pending))
		);
		app.set(data({ me: manager }));
		const controller = new AbortController();
		const first = check(vi.fn(), controller.signal);
		controller.abort();
		response.resolve(Response.json(pending));
		await first;
		expect(toast.items).toHaveLength(0);
		await check();
		expect(toast.items).toHaveLength(1);
	});
});

describe('app context', () => {
	it('refreshMe обновляет права текущего сеанса и не теряет параллельное чтение справочников', async () => {
		const clock = Promise.withResolvers<Response>();
		const readingClock = Promise.withResolvers<void>();
		app.set(data());
		app.point = 1;
		vi.stubGlobal('fetch', async (url: string) => {
			const path = new URL(url, location.origin).pathname;
			if (path.endsWith('/statuses')) return Response.json(STATUSES);
			if (path.endsWith('/service-points')) return Response.json(POINTS);
			if (path.endsWith('/auth/me'))
				return Response.json(user({ permissions: ['cash_view'], name: 'Новое имя' }));
			if (path.endsWith('/server-info')) {
				readingClock.resolve();
				return clock.promise;
			}
			return Response.json({ ...SETTINGS, timezone: 'Europe/Moscow', ready_stale_days: 15 });
		});
		const catalogs = app.refreshCatalogs();
		await readingClock.promise;
		expect(app.can('cash_view')).toBe(false);
		await app.refreshMe();
		expect(app.can('cash_view')).toBe(true);
		clock.resolve(Response.json(SERVER));
		await catalogs;
		expect(app.settings.ready_stale_days).toBe(15);
		expect(app.point).toBe(1);
		expect(app.me.name).toBe('Новое имя');
	});

	it.each(['set', 'reset', 'refreshMe'])(
		'прежний ответ refreshMe отбрасывается после %s',
		async (action) => {
			const old = Promise.withResolvers<Response>();
			app.set(data());
			vi.stubGlobal(
				'fetch',
				vi
					.fn()
					.mockReturnValueOnce(old.promise)
					.mockResolvedValue(Response.json(user({ name: 'Новое имя' })))
			);
			const pending = app.refreshMe();
			if (action === 'reset') app.reset();
			else if (action === 'set') app.set(data({ me: user({ name: 'Новое имя' }) }));
			else await app.refreshMe();
			old.resolve(Response.json(user()));
			await pending;
			if (action === 'reset') expect(() => app.me).toThrow();
			else expect(app.me.name).toBe('Новое имя');
		}
	);
	it('расшифровка остатка и видимость статусов требуют явной поддержки сервера', () => {
		app.set(data());
		expect(app.cashOpeningSupported).toBe(true);
		expect(app.legacyCashReviewSupported).toBe(true);
		expect(app.statusVisibilitySupported).toBe(true);
		app.set(data({ server: { ...SERVER, cash_ledger: false } }));
		expect(app.cashOpeningSupported).toBe(false);
		expect(app.legacyCashReviewSupported).toBe(false);
		expect(app.statusVisibilitySupported).toBe(true);
		const old = { ...SERVER };
		Reflect.deleteProperty(old, 'cash_opening');
		Reflect.deleteProperty(old, 'legacy_cash_review');
		Reflect.deleteProperty(old, 'status_visibility');
		app.set(data({ server: old }));
		expect(app.cashOpeningSupported).toBe(false);
		expect(app.legacyCashReviewSupported).toBe(false);
		expect(app.statusVisibilitySupported).toBe(false);
		app.reset();
	});

	it('возврат по гарантии требует поддержки кассы и новой команды', () => {
		app.set(data());
		expect(app.warrantyRefundSupported).toBe(true);
		const old = { ...SERVER };
		Reflect.deleteProperty(old, 'warranty_refund');
		app.set(data({ server: old }));
		expect(app.warrantyRefundSupported).toBe(false);
		app.set(data({ server: { ...SERVER, cash_ledger: false } }));
		expect(app.warrantyRefundSupported).toBe(false);
		app.reset();
	});
	it('справочник требует явной поддержки сервера и работает независимо от кассы', () => {
		app.set(data({ server: { ...SERVER, cash_ledger: false, stock_operations: false } }));
		expect(app.stockCatalogSupported).toBe(true);
		const old = { ...SERVER };
		Reflect.deleteProperty(old, 'stock_catalog');
		app.set(data({ server: old }));
		expect(app.stockCatalogSupported).toBe(false);
		Reflect.set(old, 'stock_catalog', 'true');
		app.set(data({ server: old }));
		expect(app.stockCatalogSupported).toBe(false);
		app.reset();
		expect(app.stockCatalogSupported).toBe(false);
	});

	it('создание с оплатой требует явной поддержки новой команды, кассы и склада', () => {
		app.set(data());
		expect(app.stockEntryPurchaseSupported).toBe(true);
		for (const field of [
			'stock_entry_purchase',
			'stock_catalog',
			'stock_operations',
			'cash_ledger'
		]) {
			const old = { ...SERVER };
			Reflect.deleteProperty(old, field);
			app.set(data({ server: old }));
			expect(app.stockEntryPurchaseSupported).toBe(false);
		}
		app.reset();
		expect(app.stockEntryPurchaseSupported).toBe(false);
	});

	it('включает операции с деньгами только на сервере с поддержкой склада и кассы', () => {
		app.set(data());
		expect(app.stockOperationsSupported).toBe(true);
		const old = { ...SERVER };
		Reflect.deleteProperty(old, 'stock_operations');
		app.set(data({ server: old }));
		expect(app.stockOperationsSupported).toBe(false);
		app.set(data({ server: { ...SERVER, cash_ledger: false } }));
		expect(app.stockOperationsSupported).toBe(false);
		app.reset();
		expect(app.stockOperationsSupported).toBe(false);
	});

	it('answers what the user may do and finds statuses', () => {
		app.set(data());
		expect(app.can('orders_create')).toBe(true);
		expect(app.can('settings_manage')).toBe(false);
		expect(app.statusById(3)?.name).toBe('Готов');
		expect(app.statusById(99)).toBeUndefined();
		expect(app.activePoints.map((p) => p.name)).toEqual(['Центр']);
	});

	it('takes the currency of the settings for every amount, and forgets it on reset', async () => {
		app.set(data({ settings: { ...SETTINGS, currency_symbol: '$' } }));
		expect(formatMoney(650000)).toBe('6\u202f500\u00a0$');
		vi.stubGlobal(
			'fetch',
			vi.fn(async (url: string) => {
				const path = new URL(url, 'http://localhost').pathname;
				const body = path.endsWith('/statuses')
					? STATUSES
					: path.endsWith('/service-points')
						? POINTS
						: { ...SETTINGS, currency_symbol: '€' };
				return new Response(JSON.stringify(body), { status: 200 });
			})
		);
		await app.refreshCatalogs();
		expect(formatMoney(650000)).toBe('6\u202f500\u00a0€');
		app.reset();
		expect(formatMoney(650000)).toBe('6\u202f500\u00a0₽');
	});

	it('keeps the chosen point on the device; an archived or unknown one is «Все точки»', () => {
		localStorage.setItem(POINT_KEY, '1');
		app.set(data());
		expect(app.point).toBe(1);
		app.point = null;
		expect(localStorage.getItem(POINT_KEY)).toBeNull();
		app.point = 1;
		expect(localStorage.getItem(POINT_KEY)).toBe('1');

		localStorage.setItem(POINT_KEY, '2');
		app.set(data());
		expect(app.point).toBeNull();
		localStorage.setItem(POINT_KEY, 'x');
		app.set(data());
		expect(app.point).toBeNull();
	});

	it.each([
		['Asia/Yekaterinburg', 10, 'Asia/Vladivostok', 15],
		['Asia/Vladivostok', 15, 'Europe/Samara', 9]
	] as const)(
		'при смене %s (%i ч) на %s (%i ч) часы мастерской сразу идут по новой зоне',
		async (previous, before, timezone, hour) => {
			vi.useFakeTimers();
			try {
				vi.setSystemTime(new Date('2026-12-01T04:30:00Z'));
				const time = (h: number) => '2026-12-01T' + String(h).padStart(2, '0') + ':00:00';
				app.set(data({ settings: { ...SETTINGS, timezone: previous } }));
				serverClock.sync(time(before), previous);
				vi.stubGlobal(
					'fetch',
					vi.fn(async (url: string) => {
						const path = new URL(url, 'http://localhost').pathname;
						const body = path.endsWith('/server-info')
							? { ...SERVER, server_time: time(hour) }
							: path.endsWith('/statuses')
								? STATUSES
								: path.endsWith('/service-points')
									? POINTS
									: { ...SETTINGS, timezone };
						return Response.json(body, { headers: { Date: 'Tue, 01 Dec 2026 05:00:00 GMT' } });
					})
				);
				await app.refreshCatalogs();
				expect(app.settings.timezone).toBe(timezone);
				vi.advanceTimersByTime(5000);
				expect(serverClock.now()).toMatchObject({ hour, minute: 0, second: 5 });
			} finally {
				vi.useRealTimers();
			}
		}
	);

	it('сверяет часы по запросу даже при прежнем названии зоны', async () => {
		const timezone = 'Europe/Samara';
		const settings = { ...SETTINGS, timezone };
		app.set(data({ settings }));
		serverClock.sync('2026-12-01T15:00:00', timezone);
		vi.stubGlobal('fetch', async (url: string) => {
			const path = new URL(url, 'http://localhost').pathname;
			if (path.endsWith('/statuses')) return Response.json(STATUSES);
			if (path.endsWith('/service-points')) return Response.json(POINTS);
			if (path.endsWith('/server-info'))
				return Response.json({ ...SERVER, server_time: '2026-12-01T09:00:00' });
			return Response.json(settings);
		});
		await app.refreshCatalogs({ syncClock: true });
		expect(serverClock.now().hour).toBe(9);
	});

	it.each(['старый', 'новый'])(
		'сохраняет новую зону и часы, когда первым завершился %s запрос справочников',
		async (first) => {
			const previous = 'Asia/Vladivostok';
			const timezone = 'Europe/Samara';
			app.set(data({ settings: { ...SETTINGS, timezone: previous } }));
			serverClock.sync('2026-12-01T15:00:00', previous);
			const statuses = Promise.withResolvers<Response>();
			const clock = Promise.withResolvers<void>();
			const readingClock = Promise.withResolvers<void>();
			let old = true;
			vi.stubGlobal('fetch', async (url: string) => {
				const path = new URL(url, 'http://localhost').pathname;
				if (path.endsWith('/statuses')) return old ? statuses.promise : Response.json(STATUSES);
				if (path.endsWith('/service-points')) return Response.json(POINTS);
				if (path.endsWith('/server-info')) {
					readingClock.resolve();
					await clock.promise;
					return Response.json({ ...SERVER, server_time: '2026-12-01T09:00:00' });
				}
				return Response.json({ ...SETTINGS, timezone: old ? previous : timezone });
			});
			const earlier = app.refreshCatalogs();
			old = false;
			const latest = app.refreshCatalogs();
			await readingClock.promise;
			const finishOld = () => statuses.resolve(Response.json(STATUSES));
			const finishNew = () => clock.resolve();
			if (first === 'старый') {
				finishOld();
				await earlier;
				finishNew();
			} else {
				finishNew();
				await latest;
				finishOld();
			}
			await Promise.all([earlier, latest]);
			expect(app.settings.timezone).toBe(timezone);
			expect(serverClock.now().hour).toBe(9);
		}
	);

	it.each(['set', 'reset'])('запоздавшие справочники не меняют сеанс после %s', async (action) => {
		const settings = Promise.withResolvers<Response>();
		app.set(data());
		vi.stubGlobal('fetch', async (url: string) => {
			const path = new URL(url, 'http://localhost').pathname;
			if (path.endsWith('/statuses')) return Response.json(STATUSES);
			if (path.endsWith('/service-points')) return Response.json(POINTS);
			return settings.promise;
		});
		const reading = app.refreshCatalogs();
		if (action === 'reset') app.reset();
		else app.set(data({ settings: { ...SETTINGS, ready_stale_days: 22 } }));
		settings.resolve(Response.json({ ...SETTINGS, ready_stale_days: 11 }));
		await reading;
		if (action === 'reset') expect(() => app.settings).toThrow();
		else expect(app.settings.ready_stale_days).toBe(22);
	});

	it('refreshCatalogs takes new statuses, points and settings from the server', async () => {
		app.set(data());
		const renamed = STATUSES.map((s) => (s.id === 3 ? { ...s, name: 'Готов к выдаче' } : s));
		vi.stubGlobal(
			'fetch',
			vi.fn(async (url: string) => {
				const path = new URL(url, 'http://localhost').pathname;
				const body = path.endsWith('/statuses')
					? renamed
					: path.endsWith('/service-points')
						? POINTS.slice(0, 1)
						: { ...SETTINGS, ready_stale_days: 10 };
				return new Response(JSON.stringify(body), { status: 200 });
			})
		);
		await app.refreshCatalogs();
		expect(app.statusById(3)?.name).toBe('Готов к выдаче');
		expect(app.points).toHaveLength(1);
		expect(app.settings.ready_stale_days).toBe(10);
		expect(app.me.name).toBe('Тестовый');
	});
});

describe('the catalogs of the program', () => {
	// The server as it is: archived statuses and points only when asked for.
	const OLD_STATUS = {
		id: 9,
		name: 'Старый',
		kind: 'open' as const,
		color: 'gray',
		warranty_intake: false,
		sort_order: 9,
		archived: true
	};
	function serverWithArchive() {
		const fetch = vi.fn(async (url: string) => {
			const u = new URL(url, 'http://localhost');
			const all = u.searchParams.get('include_archived') === 'true';
			const body = u.pathname.endsWith('/statuses')
				? all
					? [...STATUSES, OLD_STATUS]
					: STATUSES
				: u.pathname.endsWith('/service-points')
					? all
						? POINTS
						: POINTS.filter((p) => !p.archived)
					: SETTINGS;
			return new Response(JSON.stringify(body), { status: 200 });
		});
		vi.stubGlobal('fetch', fetch);
		return fetch;
	}

	it('сводка с новыми статусами один раз запрашивает их и скрывает неполные итоги до ответа', async () => {
		vi.useFakeTimers();
		const reply = Promise.withResolvers<Response>();
		const requests: string[] = [];
		app.set(data({ me: user({ permissions: [] }) }));
		vi.stubGlobal('fetch', async (url: string) => {
			const u = new URL(url, location.origin);
			if (u.pathname.endsWith('/orders/summary'))
				return Response.json({
					by_status: [
						{ status_id: 1, count: 2 },
						{ status_id: 9, count: 3 },
						{ status_id: 10, count: 7 }
					],
					need_call: 2,
					need_parts: 1,
					overdue_diagnostics: 0,
					stale_ready: 0
				});
			requests.push(u.pathname + u.search);
			return reply.promise;
		});
		const chip = (id: string) =>
			quickFilterItems(app.statuses, summary.current).main.find((item) => item.id === id)?.count;
		try {
			summary.refresh(null);
			await vi.advanceTimersByTimeAsync(0);
			expect(summary.current?.need_call).toBe(2);
			expect(currentOrderCount(summary.current, app.statuses)).toBeUndefined();
			expect(chip('current')).toBeUndefined();
			expect(chip('1')).toBe(2);
			summary.refresh(null);
			await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
			expect(requests).toEqual(['/api/v1/statuses?include_archived=true']);
			reply.resolve(
				Response.json([
					...STATUSES,
					{ ...OLD_STATUS, kind: 'ready' },
					{ ...OLD_STATUS, id: 10, kind: 'issued' }
				])
			);
			await vi.advanceTimersByTimeAsync(0);
			expect(currentOrderCount(summary.current, app.statuses)).toBe(5);
			expect(chip('current')).toBe(5);
			expect(chip('issued')).toBe(7);
			expect(chip('work')).toBe(2);
			summary.refresh(null);
			await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
			expect(requests).toHaveLength(1);
		} finally {
			summary.reset();
			app.reset();
			vi.useRealTimers();
		}
	});

	it('сбой сети допускает повтор, но при недоступном статусе не опрашивает справочник на каждую сводку', async () => {
		app.set(data());
		const fetch = vi
			.fn()
			.mockRejectedValueOnce(new Error('Нет связи'))
			.mockResolvedValueOnce(Response.json(STATUSES));
		vi.stubGlobal('fetch', fetch);
		await app.ensureStatuses([1]);
		expect(fetch).not.toHaveBeenCalled();
		await app.ensureStatuses([9]);
		await app.ensureStatuses([9]);
		await app.ensureStatuses([9]);
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(app.statusById(9)).toBeUndefined();
	});

	it('запоздавшее общее обновление сохраняет уже полученный по сводке статус', async () => {
		app.set(data());
		const settings = Promise.withResolvers<Response>();
		let reads = 0;
		vi.stubGlobal('fetch', async (url: string) => {
			const path = new URL(url, location.origin).pathname;
			if (path.endsWith('/statuses'))
				return Response.json(++reads === 1 ? STATUSES : [...STATUSES, OLD_STATUS]);
			if (path.endsWith('/service-points')) return Response.json(POINTS.slice(0, 1));
			return settings.promise;
		});
		const catalogs = app.refreshCatalogs();
		await app.ensureStatuses([OLD_STATUS.id]);
		expect(app.statusById(OLD_STATUS.id)).toEqual(OLD_STATUS);

		settings.resolve(Response.json({ ...SETTINGS, ready_stale_days: 15 }));
		await catalogs;
		expect(app.statusById(OLD_STATUS.id)).toEqual(OLD_STATUS);
		expect(app.settings.ready_stale_days).toBe(15);
		expect(app.points).toHaveLength(1);
	});

	it('запоздавший ответ по неизвестному статусу не попадает в другой сеанс', async () => {
		const response = Promise.withResolvers<Response>();
		app.set(data());
		vi.stubGlobal('fetch', () => response.promise);
		const pending = app.ensureStatuses([OLD_STATUS.id]);
		app.set(data({ me: user({ user_id: 2 }) }));
		response.resolve(Response.json([...STATUSES, OLD_STATUS]));
		await pending;
		expect(app.statusById(OLD_STATUS.id)).toBeUndefined();
	});

	it('are read with the archived statuses and points: their orders keep a status and a point', async () => {
		serverWithArchive();
		const [statuses, points, settings] = await readCatalogs();
		expect(statuses.map((s) => s.id)).toContain(OLD_STATUS.id);
		expect(points.map((p) => p.name)).toEqual(['Центр', 'Склад']);
		expect(settings).toEqual(SETTINGS);
	});

	it('refreshCatalogs keeps the archived ones too; only the live points can be chosen', async () => {
		app.set(data({ statuses: STATUSES, points: POINTS }));
		serverWithArchive();
		await app.refreshCatalogs();
		expect(app.statusById(OLD_STATUS.id)?.name).toBe('Старый');
		expect(app.points.find((p) => p.id === 2)?.name).toBe('Склад');
		expect(app.activePoints.map((p) => p.name)).toEqual(['Центр']);
	});
});
it('не переносит доступ к этикеткам между сеансами и не опрашивает прежний сервер', async () => {
	const prior = Promise.withResolvers<Response>();
	const get = vi
		.fn()
		.mockReturnValueOnce(prior.promise)
		.mockResolvedValue(Response.json({ enabled: true }));
	vi.stubGlobal('fetch', get);
	const enabled = data({
		server: { ...SERVER, thermal_labels: true },
		me: user({ permissions: ['labels_print'] })
	});
	app.set(enabled);
	const request = app.refreshLabels();
	app.set(data());
	await app.refreshLabels();
	expect(get).toHaveBeenCalledTimes(1);
	prior.resolve(Response.json({ enabled: true }));
	await request;
	expect(app.labelsEnabled).toBe(false);
	app.set(enabled);
	await app.refreshLabels();
	expect(app.labelsEnabled).toBe(true);
	app.reset();
	expect(app.labelsEnabled).toBe(false);
});
