import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import { orderPanel } from '#lib/orders/panel.svelte.js';
import { emitOrderChanged } from '#lib/orders/events.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import type { ReportTotals } from '$api/ReportTotals';
import { ApiError } from '#lib/api/client.js';
import Page from './+page.svelte';

const api = vi.hoisted(() => ({
	orderReport: vi.fn(),
	orderReportDetails: vi.fn(),
	receiptsReport: vi.fn(),
	movesReport: vi.fn(),
	watchListChanges: vi.fn(() => () => {})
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
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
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
	expect(orderReport.mock.calls[1]?.[0]).toEqual(orderReport.mock.calls[0]?.[0]);
	expect(screen.queryByText('Не удалось построить отчёт')).toBeNull();
});

it.each(['buyout', 'warranty_rejected', null] as const)(
	'сверяет итоги расшифровки со столбиком, отличается %s',
	async (field) => {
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

it.each(['orders', 'moves', 'receipts'] as const)(
	'обновляет %s после закрытия панели и локального изменения заказа',
	async (tab) => {
		url.searchParams.set('tab', tab);
		const read =
			tab === 'orders' ? api.orderReport : tab === 'moves' ? api.movesReport : api.receiptsReport;
		read.mockReturnValue(new Promise(() => {}));
		render(Page, {}, { wrapper: Tooltip.Provider });
		expect(read).toHaveBeenCalledOnce();
		expect(api.watchListChanges).toHaveBeenCalledTimes(tab === 'receipts' ? 1 : 0);
		await orderPanel.open(12);
		await tick();
		emitOrderChanged(order(12));
		expect(read).toHaveBeenCalledOnce();
		await orderPanel.close();
		await tick();
		expect(read).toHaveBeenCalledTimes(2);
		emitOrderChanged(order(12));
		await waitFor(() => expect(read).toHaveBeenCalledTimes(3));
	}
);
