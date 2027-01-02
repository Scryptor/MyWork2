import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { menuCommand } from './menu.test-helper.js';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import ReportOrdersPanel from './ReportOrdersPanelHarness.test-helper.svelte';

const api = vi.hoisted(() => ({ orderReportDetails: vi.fn() }));
vi.mock('#lib/api/reports.js', () => api);

const query = { from: '2026-11-17', to: '2026-11-17', brand: 'Альфа' };
const props = () => ({
	open: true,
	title: 'Выданные заказы за 17 ноября',
	query,
	onorder: vi.fn(),
	onclose: vi.fn()
});
const data = {
	totals: {
		orders: 2,
		costs: 50000,
		revenue: 1700000,
		profit: 1650000,
		discounts: 0,
		waiver: 0,
		buyout: 0,
		without_repair: 0,
		workshop: 1310000,
		master_pay: 340000
	},
	rows: [
		{
			id: 21,
			device: 'Планшет Альфа',
			issued_at: '2026-11-17T14:37:00',
			client_name: 'Клиент А',
			master: 'Мастер Б',
			work_done: 'Замена экрана',
			discount: 20000,
			urgency_fee: 0,
			waiver: 0,
			buyout: 0,
			costs: 50000,
			revenue: 900000,
			profit: 850000,
			master_percent: 40,
			workshop: 510000,
			master_pay: 340000
		},
		{
			id: 24,
			device: 'Ноутбук Альфа',
			issued_at: null,
			client_name: '',
			master: '',
			work_done: '',
			discount: 0,
			urgency_fee: 0,
			waiver: 0,
			buyout: 0,
			costs: 0,
			revenue: 800000,
			profit: 800000,
			master_percent: null,
			workshop: 800000,
			master_pay: 0
		}
	]
};

beforeEach(() => {
	api.orderReportDetails.mockReset();
});

describe('ReportOrdersPanel', () => {
	it('копирует одно значение без подписи и остальных полей заказа', async () => {
		userEvent.setup();
		api.orderReportDetails.mockResolvedValue(data);
		render(ReportOrdersPanel, props());
		const row = within(await screen.findByRole('button', { name: /№ 21/ }));
		for (const value of ['Клиент А', '9 000 ₽', '№ 21', 'Планшет Альфа']) {
			const copy = await menuCommand(row.getByText(value), 'Скопировать значение ячейки');
			await copy();
			expect((await navigator.clipboard.readText()).replace(/\s/g, ' ')).toBe(value);
		}
	});

	it('различает нулевую ставку и отсутствие мастера, показывает копейки и итог', async () => {
		api.orderReportDetails.mockResolvedValue({
			totals: { ...data.totals, orders: 3, master_pay: 340003 },
			rows: [
				{ ...data.rows[0], master_pay: 340003 },
				data.rows[1],
				{ ...data.rows[0], id: 25, master_percent: 0, master_pay: 0 }
			]
		});
		render(ReportOrdersPanel, props());
		expect(await screen.findByRole('button', { name: /№ 21/ })).toHaveAccessibleDescription(
			/Мастеру · 40 % 3\s400,03\s₽/
		);
		expect(screen.getByRole('button', { name: /№ 24/ })).toHaveAccessibleDescription(
			/Мастеру 0\s₽/
		);
		expect(screen.getByRole('button', { name: /№ 25/ })).toHaveAccessibleDescription(
			/Мастеру · 0 % 0\s₽/
		);
		expect(screen.getAllByText('3 400,03 ₽')).toHaveLength(2);
	});
	it('shows the totals and opens a row among the orders matching the selected period', async () => {
		api.orderReportDetails.mockResolvedValue(data);
		const options = props();
		render(ReportOrdersPanel, options);
		const panel = within(screen.getByRole('dialog', { name: options.title }));
		const row = await panel.findByRole('button', { name: /№ 21.*Планшет Альфа/ });
		expect(api.orderReportDetails).toHaveBeenCalledWith(query, expect.any(AbortSignal));
		expect(panel.getByText('2 заказа')).toBeVisible();
		for (const sum of ['17 000 ₽', '16 500 ₽', '500 ₽', '13 100 ₽']) {
			expect(panel.getAllByText(sum)[0]).toBeVisible();
		}
		for (const value of [
			'9 000 ₽',
			'8 500 ₽',
			'5 100 ₽',
			'500 ₽',
			'200 ₽',
			'Клиент А',
			'Мастер Б',
			'Замена экрана',
			'17 ноября 2026, 14:37'
		]) {
			expect(within(row).getByText(value)).toBeVisible();
		}
		const spare = panel.getByRole('button', { name: /№ 24/ });
		expect(within(spare).queryByText('Скидка')).toBeNull();
		expect(within(spare).queryByText('Клиент')).toBeNull();
		await fireEvent.click(row);
		expect(options.onorder).toHaveBeenCalledWith(21, [21, 24]);
		expect(row).toHaveFocus();
		await fireEvent.click(panel.getByRole('button', { name: 'Закрыть' }));
		expect(options.onclose).toHaveBeenCalledOnce();
	});

	it('не показывает справочные начисления в заказах при распределении долей', async () => {
		api.orderReportDetails.mockResolvedValue(data);
		render(ReportOrdersPanel, { ...props(), showOrderPay: false });
		await screen.findByRole('button', { name: /№ 21/ });
		expect(screen.queryByText('Мастерской')).toBeNull();
		expect(screen.queryByText(/Мастеру ·/)).toBeNull();
		expect(screen.queryByText('Оплата мастерам')).toBeNull();
	});

	it('ignores a late response for the previous date and cancels outstanding requests on close', async () => {
		const first = Promise.withResolvers<typeof data>();
		const last = Promise.withResolvers<typeof data>();
		api.orderReportDetails.mockReturnValueOnce(first.promise).mockReturnValueOnce(last.promise);
		const onloaded = vi.fn();
		const { rerender } = render(ReportOrdersPanel, { ...props(), onloaded });
		await waitFor(() => expect(api.orderReportDetails).toHaveBeenCalledOnce());
		const firstSignal = api.orderReportDetails.mock.calls[0]![1] as AbortSignal;
		await rerender({
			query: { ...query, from: '2026-11-18', to: '2026-11-18' },
			title: 'Выданные заказы за 18 ноября'
		});
		expect(firstSignal.aborted).toBe(true);
		const totals = { ...data.totals, orders: 1, costs: 0, revenue: 800000, profit: 800000 };
		last.resolve({ totals, rows: [data.rows[1]!] });
		await screen.findByRole('button', { name: /№ 24/ });
		first.resolve(data);
		await tick();
		expect(screen.queryByRole('button', { name: /№ 21/ })).toBeNull();
		expect(onloaded).toHaveBeenCalledExactlyOnceWith(totals);
		api.orderReportDetails.mockReturnValueOnce(new Promise(() => {}));
		await rerender({ query });
		const finalSignal = api.orderReportDetails.mock.calls.at(-1)![1] as AbortSignal;
		await rerender({ open: false });
		expect(finalSignal.aborted).toBe(true);
		expect(screen.queryByRole('dialog')).toBeNull();
	});

	it('offers another attempt when the details fail to load', async () => {
		api.orderReportDetails
			.mockRejectedValueOnce(new Error('Ошибка сети'))
			.mockResolvedValueOnce(data);
		render(ReportOrdersPanel, props());
		await fireEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
		expect(await screen.findByRole('button', { name: /№ 21/ })).toBeVisible();
	});

	it('refreshes in place after returning from the overlaid card', async () => {
		const changed = Promise.withResolvers<typeof data>();
		api.orderReportDetails.mockResolvedValueOnce(data).mockReturnValueOnce(changed.promise);
		const { rerender } = render(ReportOrdersPanel, props());
		const row = await screen.findByRole('button', { name: /№ 21/ });
		await rerender({ revision: 1 });
		expect(row).toBeVisible();
		changed.resolve({ ...data, rows: [{ ...data.rows[0]!, work_done: 'Замена аккумулятора' }] });
		expect(await screen.findByText('Замена аккумулятора')).toBeVisible();
		expect(screen.getByRole('button', { name: /№ 21/ })).toBe(row);
	});

	it('shows fifty more orders at a time and keeps the expanded list until the period changes', async () => {
		const rows = Array.from({ length: 103 }, (_, index) => ({ ...data.rows[1]!, id: index + 1 }));
		api.orderReportDetails.mockResolvedValue({
			rows,
			totals: { ...data.totals, orders: rows.length }
		});
		const { rerender } = render(ReportOrdersPanel, props());
		const items = () => within(screen.getByRole('list')).getAllByRole('listitem');
		await screen.findByRole('list');
		expect(items()).toHaveLength(50);
		const more = () => screen.getByRole('button', { name: 'Показать ещё' });
		await fireEvent.click(more());
		expect(items()).toHaveLength(100);
		await rerender({ revision: 1 });
		expect(items()).toHaveLength(100);
		await fireEvent.click(more());
		expect(items()).toHaveLength(103);
		expect(within(items()[100]!).getByRole('button')).toHaveFocus();
		expect(screen.queryByRole('button', { name: 'Показать ещё' })).toBeNull();
		await rerender({ query: { ...query, from: '2026-11-18', to: '2026-11-18' } });
		await screen.findByRole('list');
		expect(items()).toHaveLength(50);
	});
});

it('в детализации отдельно видны уступки и суммы выкупа', async () => {
	api.orderReportDetails.mockResolvedValue({
		...data,
		rows: [
			{ ...data.rows[0], waiver: 50_000 },
			{ ...data.rows[1], buyout: 400_000 }
		]
	});
	render(ReportOrdersPanel, props());
	expect(await screen.findByRole('button', { name: /№ 21/ })).toHaveAccessibleDescription(
		/Уступка 500\s₽/
	);
	expect(screen.getByRole('button', { name: /№ 24/ })).toHaveAccessibleDescription(
		/Согласовано к выплате 4\s000\s₽/
	);
});
