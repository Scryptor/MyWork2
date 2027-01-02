import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { parseLocalDateTime } from '#lib/format/date.js';
import { orderPanel } from '#lib/orders/panel.svelte.js';
import { emitOrderChanged, emitOrderPaid } from '#lib/orders/events.js';
import { menuCommand } from '#lib/reports/menu.test-helper.js';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
import userEvent from '@testing-library/user-event';
import type { DebtReport } from '$api/DebtReport';
import { order } from '#lib/app/fixtures.test-helper.js';
import type { ReportTotals } from '$api/ReportTotals';
import { ApiError } from '#lib/api/client.js';
import Page from './+page.svelte';

const api = vi.hoisted(() => ({
	orderReport: vi.fn(),
	debtReport: vi.fn(),
	orderReportDetails: vi.fn(),
	receiptsReport: vi.fn(),
	movesReport: vi.fn(),
	watchListChanges: vi.fn<(topic: string, refresh: () => void) => () => void>(() => () => {})
}));
const { orderReport } = api;
vi.mock('#lib/api/reports.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
vi.mock('#lib/ui/Chart.svelte', async () => ({
	default: (await import('#lib/reports/ChartStub.test-helper.svelte')).default
}));
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/masters.js', () => ({ listMasters: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: () => true, settings: { timezone: 'Europe/Moscow' }, points: [] }
}));
vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: vi.fn() }));
const url = vi.hoisted(() => new URL('http://localhost/reports'));
vi.mock('$app/state', () => ({ page: { url } }));

beforeEach(() => {
	vi.clearAllMocks();
	url.search = '?period=all&b=Марка';
	orderPanel.reset();
});

it('после ошибки запрашивает отчёт повторно с теми же фильтрами', async () => {
	orderReport
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
		.mockReturnValueOnce(new Promise(() => {}));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByText('Не удалось построить отчёт');
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(orderReport).toHaveBeenCalledTimes(2);
	const filter = orderReport.mock.calls[0]![0];
	expect(filter).toMatchObject({ brand: 'Марка' });
	expect(filter.from).toBeUndefined();
	expect(filter.to).toBeUndefined();
	expect(orderReport.mock.calls[1]![0]).toEqual(filter);
	expect(screen.queryByText('Не удалось построить отчёт')).toBeNull();
});

const totals: ReportTotals = {
	orders: 1,
	without_repair: 0,
	repeat_defects: 0,
	warranty_cases: 0,
	warranty_covered: 0,
	warranty_rejected: 0,
	warranty_no_fault: 0,
	warranty_costs: 0,
	warranty_extras: 0,
	revenue: 100,
	discounts: 0,
	waiver: 0,
	buyout: 0,
	costs: 0,
	profit: 100,
	workshop: 100,
	master_pay: 0
};

const reportWithFinance = {
	totals,
	groups: [],
	timeline: [],
	step: 'day',
	master_percent: 0,
	master_percents: [],
	finance: {
		workshop: 100,
		expenses: 0,
		paid: 0,
		categories: [],
		history: { version: 0, rules: [], reserves: [] },
		periods: [
			{
				from: null,
				to: null,
				mode: 'orders',
				profit: 100,
				after_expenses: 100,
				paid: 0,
				workshop: 100,
				expenses: 0,
				payouts: [],
				costs: [],
				reserves: []
			}
		]
	}
};

it('при смене дня сохраняет черновик на прежнюю дату до отмены', async () => {
	localStorage.clear();
	url.search = '?period=today';
	const now = vi
		.spyOn(serverClock, 'now')
		.mockReturnValue(parseLocalDateTime('2026-11-30T23:59:58')!);
	const clock = vi.spyOn(serverClock, 'watchDay').mockReturnValue(() => {});
	try {
		orderReport.mockResolvedValue(reportWithFinance);
		render(Page, {}, { wrapper: Tooltip.Provider });
		await fireEvent.click(await screen.findByRole('button', { name: /Итог за период/ }));
		await fireEvent.click(screen.getByRole('button', { name: 'Добавить резерв' }));
		await fireEvent.input(screen.getByLabelText('Название резерва'), {
			target: { value: 'На аренду' }
		});
		const update = clock.mock.calls[0]![1];
		expect(orderReport.mock.lastCall![0].from).toBe('2026-11-30');
		update('2026-12-01');
		await tick();
		expect(screen.getByLabelText('Название резерва')).toHaveValue('На аренду');
		expect(orderReport).toHaveBeenCalledOnce();
		await fireEvent.click(screen.getByRole('button', { name: 'Отменить' }));
		await waitFor(() => expect(orderReport).toHaveBeenCalledTimes(2));
		expect(orderReport.mock.lastCall![0].from).toBe('2026-12-01');
	} finally {
		clock.mockRestore();
		now.mockRestore();
	}
});

it('сохраняет черновик при сетевой ошибке обновления и скрывает отчёт при отзыве доступа', async () => {
	localStorage.clear();
	url.search = '?period=today';
	orderReport
		.mockResolvedValueOnce(reportWithFinance)
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет доступа', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await fireEvent.click(await screen.findByRole('button', { name: /Итог за период/ }));
	await fireEvent.click(screen.getByRole('button', { name: 'Добавить резерв' }));
	await fireEvent.input(screen.getByLabelText('Название резерва'), { target: { value: 'Аренда' } });
	emitOrderChanged(order(12));
	await screen.findByText('Не удалось построить отчёт');
	expect(screen.getByLabelText('Название резерва')).toHaveValue('Аренда');
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await waitFor(() => expect(screen.queryByLabelText('Название резерва')).toBeNull());
	expect(orderReport).toHaveBeenCalledTimes(3);
});

it.each(['buyout', 'warranty_rejected', null] as const)(
	'сверяет итоги расшифровки со столбиком, отличается %s',
	async (field) => {
		const start = '2026-11-24';
		url.searchParams.set('point', start);
		orderReport.mockResolvedValue({
			totals,
			groups: [],
			step: 'day',
			timeline: [{ start, totals }],
			master_percent: 0,
			master_percents: [],
			finance: null
		});
		api.orderReportDetails.mockResolvedValue({
			totals: field ? { ...totals, [field]: 1 } : { ...totals },
			rows: []
		});
		render(Page, {}, { wrapper: Tooltip.Provider });
		await waitFor(() => expect(api.orderReportDetails).toHaveBeenCalledOnce());
		await tick();
		expect(orderReport).toHaveBeenCalledTimes(field ? 2 : 1);
	}
);

it('оплата в открытой панели сразу отменяет напоминание, пока отчёт перечитывается', async () => {
	userEvent.setup();
	url.search = '?tab=debts';
	const next = Promise.withResolvers<DebtReport>();
	api.debtReport
		.mockResolvedValueOnce({
			clients: [
				{
					client_id: 3,
					client_name: 'Пример',
					total: 70000,
					orders: [{ id: 12, remaining: 70000, issued_at: null }]
				}
			],
			total: 70000,
			review: []
		})
		.mockReturnValueOnce(next.promise);
	render(Page, {}, { wrapper: Tooltip.Provider });
	const button = await screen.findByRole('button', { name: '№ 12' });
	await orderPanel.open(12);
	await tick();
	const copy = await menuCommand(button, 'Скопировать сообщение о долге');
	await navigator.clipboard.writeText('До оплаты');
	emitOrderPaid(12, { paid: 70000, prepayment: 0, written: true });
	await tick();
	await copy();
	expect(await navigator.clipboard.readText()).toBe('До оплаты');
	await waitFor(() => expect(api.debtReport).toHaveBeenCalledTimes(2));
	await fireEvent.contextMenu(button);
	expect(menuRuntime.current).toBeNull();
	next.resolve({ clients: [], total: 0, review: [] });
	await waitFor(() => expect(button).not.toBeInTheDocument());
});

it.each(['orders', 'moves', 'receipts'] as const)(
	'обновляет %s после закрытия панели и локального изменения заказа',
	async (tab) => {
		url.searchParams.set('tab', tab);
		const read =
			tab === 'orders' ? api.orderReport : tab === 'moves' ? api.movesReport : api.receiptsReport;
		read.mockReturnValue(new Promise(() => {}));
		render(Page, {}, { wrapper: Tooltip.Provider });
		expect(read).toHaveBeenCalledOnce();
		expect(api.watchListChanges).toHaveBeenCalledTimes(tab === 'moves' ? 0 : 1);
		await orderPanel.open(12);
		await tick();
		emitOrderChanged(order(12));
		expect(read).toHaveBeenCalledOnce();
		await orderPanel.close();
		await tick();
		expect(read).toHaveBeenCalledTimes(2);
		emitOrderChanged(order(12));
		await waitFor(() => expect(read).toHaveBeenCalledTimes(3));
		if (tab === 'orders') {
			const [topic, refresh] = api.watchListChanges.mock.calls.at(-1)!;
			expect(topic).toBe('orders');
			refresh();
			await waitFor(() => expect(read).toHaveBeenCalledTimes(4));
		}
	}
);
