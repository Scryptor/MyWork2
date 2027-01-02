import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import type { OrderReport } from '$api/OrderReport';
import type { ReportGroupBy } from '$api/ReportGroupBy';
import type { ReportTotals } from '$api/ReportTotals';
import { formatMoney as format } from '#lib/format/index.js';
import OrdersReport from './OrdersReportHarness.test-helper.svelte';

vi.mock('#lib/app/context.svelte.js', () => ({
	app: { points: [{ id: 98, name: 'Центр', archived: false }] }
}));
vi.mock('#lib/ui/Chart.svelte', async () => ({
	default: (await import('./ChartStub.test-helper.svelte')).default
}));

/** As the screen reads it: the testing library folds the non-breaking spaces of the text it finds. */
const formatMoney = (kopecks: number) => format(kopecks).replace(/\s+/g, ' ');
const rub = (r: number) => r * 100;
const totals = (over: Partial<ReportTotals> = {}): ReportTotals => ({
	orders: 2,
	without_repair: 1,
	repeat_defects: 0,
	warranty_cases: 0,
	warranty_covered: 0,
	warranty_rejected: 0,
	warranty_no_fault: 0,
	warranty_costs: 0,
	warranty_extras: 0,
	revenue: rub(1400),
	discounts: rub(100),
	waiver: 0,
	buyout: 0,
	costs: rub(300),
	profit: rub(1100),
	master_pay: rub(550),
	workshop: (over.profit ?? rub(1100)) - (over.master_pay ?? rub(550)),
	...over
});
const report = (over: Partial<OrderReport> = {}): OrderReport => ({
	totals: totals(),
	groups: [
		{ key: '1', label: 'Антон', totals: totals({ orders: 1, without_repair: 0 }) },
		{ key: '', label: 'Без мастера', totals: totals({ orders: 1, revenue: rub(500) }) }
	],
	step: 'day',
	timeline: [
		{ start: '2026-11-24', totals: totals() },
		{ start: '2026-11-25', totals: totals({ orders: 0 }) }
	],
	finance: null,
	master_percent: 50,
	master_percents: [50],
	...over
});

const show = (r: OrderReport, groupBy: ReportGroupBy = 'master', ongroupchange = vi.fn()) =>
	render(OrdersReport, { report: r, groupBy, ongroupchange });

describe('OrdersReport', () => {
	it.each([
		{ rates: [40, 45], hint: 'Разные ставки' },
		{ rates: [], hint: 'Без ставки' },
		{ rates: [0], hint: 'Ставка мастера · 0 %' }
	])('показывает только применённые ставки $rates', ({ rates, hint }) => {
		show(report({ master_percents: rates }));
		const tiles = screen.getByRole('group', { name: 'Итоги' });
		expect(tiles).toHaveTextContent(hint);
		expect(tiles).not.toHaveTextContent('50 %');
	});
	it('shows issued orders and explains that profit precedes the master’s pay', async () => {
		show(report({ totals: totals({ master_pay: rub(400) }) }));
		expect(screen.getByRole('heading', { name: 'Выданные заказы' })).toBeVisible();
		const tiles = screen.getByRole('group', { name: 'Итоги' });
		expect(
			within(tiles)
				.getAllByRole('term')
				.map((term) => term.textContent?.trim())
		).toEqual(['Выручка', 'Затраты', 'Прибыль', 'Оплата мастерам', 'Мастерской']);
		expect(within(tiles).getByText(`В среднем ${formatMoney(rub(550))} с заказа`)).toBeVisible();
		const metric = (name: string) => within(within(tiles).getByRole('group', { name }));
		expect(metric('Выручка').getByText(formatMoney(rub(1400)))).toBeVisible();
		expect(metric('Выручка').getByText(`скидки: ${formatMoney(rub(100))}`)).toBeVisible();
		expect(metric('Затраты').getByText(formatMoney(rub(300)))).toBeVisible();
		expect(metric('Затраты').getByText('расходы и запчасти')).toBeVisible();
		expect(metric('Прибыль').getByText(formatMoney(rub(1100)))).toBeVisible();
		expect(screen.getByRole('group', { name: 'Выдано заказов' })).toHaveTextContent(
			'без ремонта: 1'
		);
		expect(metric('Мастерской').getByText(formatMoney(rub(700)))).toBeVisible();
		expect(metric('Мастерской').getByText('до общих расходов')).toBeVisible();
		expect(screen.getByRole('columnheader', { name: 'Мастерской' })).toBeVisible();
		expect(screen.queryByRole('button', { name: /Итог за период/ })).toBeNull();
		expect(metric('Оплата мастерам').getByText(formatMoney(rub(400)))).toBeVisible();
		expect(metric('Оплата мастерам').getByText('Ставка мастера · 50 %')).toBeVisible();
		await fireEvent.click(within(tiles).getByRole('button', { name: 'Что такое «Прибыль»' }));
		expect(within(screen.getByRole('dialog')).getByText(/до оплаты мастерам/i)).toBeVisible();
	});

	it('в режиме долей не смешивает оплату по заказам и по общей прибыли', async () => {
		localStorage.clear();
		show(
			report({
				finance: {
					history: null,
					categories: [],
					expenses: rub(100),
					paid: rub(400),
					workshop: rub(600),
					periods: [
						{
							from: '2026-11-24',
							to: '2026-11-25',
							mode: 'shares',
							profit: rub(1100),
							after_expenses: rub(1000),
							paid: rub(400),
							workshop: rub(600),
							expenses: rub(100),
							payouts: [{ name: 'Денис', bps: 4000, amount: rub(400) }],
							reserves: [],
							costs: [{ category: 'Доставка', amount: rub(100), included: true }]
						}
					]
				}
			})
		);
		const tiles = within(screen.getByRole('group', { name: 'Итоги' }));
		expect(tiles.getByRole('group', { name: 'К распределению' })).toHaveTextContent('1 000 ₽');
		expect(tiles.queryByText('Оплата мастерам')).toBeNull();
		expect(screen.queryByRole('columnheader', { name: 'Мастеру' })).toBeNull();
		const button = screen.getByRole('button', { name: /Итог за период/ });
		expect(button).toHaveAttribute('aria-expanded', 'false');
		expect(button).toHaveTextContent('600 ₽');
		await fireEvent.click(button);
		expect(screen.getByText('Денис')).toBeVisible();
		expect(screen.getByText('Участникам').parentElement).toHaveTextContent('400 ₽');
		expect(screen.getByText('Доставка')).toBeVisible();
		expect(screen.queryByRole('radio', { name: 'По долям' })).toBeNull();
		expect(screen.queryByRole('button', { name: 'Добавить резерв' })).toBeNull();
	});

	it('не вычитает убыток предыдущего правила из выплат нового периода', async () => {
		localStorage.clear();
		const day = { mode: 'shares' as const, payouts: [], reserves: [], costs: [] };
		show(
			report({
				totals: totals({ profit: rub(1000) }),
				finance: {
					history: null,
					categories: [],
					paid: rub(1000),
					workshop: rub(-100),
					expenses: rub(100),
					periods: [
						{
							...day,
							from: '2026-11-24',
							to: '2026-11-24',
							profit: 0,
							after_expenses: rub(-100),
							expenses: rub(100),
							reserves: [
								{ name: 'Аренда', point_id: 0, amount: rub(50), day: '2026-11-24' },
								{ name: 'Аренда', point_id: 98, amount: rub(50), day: '2026-11-24' }
							],
							paid: 0,
							workshop: rub(-100)
						},
						{
							...day,
							from: '2026-11-25',
							to: '2026-11-25',
							profit: rub(1000),
							after_expenses: rub(1000),
							expenses: 0,
							paid: rub(1000),
							workshop: 0
						}
					]
				}
			})
		);
		expect(screen.getByRole('group', { name: 'Начислено' })).toHaveTextContent('1 000 ₽');
		const summary = screen.getByRole('button', { name: /Итог за период/ });
		expect(summary).toHaveTextContent('−100 ₽');
		await fireEvent.click(summary);
		expect(screen.getByText(/Аренда.*Общая касса/)).toBeInTheDocument();
		expect(screen.getByText(/Аренда.*Центр/)).toBeInTheDocument();
		const sums = screen.getAllByText('Участникам');
		expect(sums).toHaveLength(2);
		expect(sums[0]!.parentElement).toHaveTextContent('0 ₽');
		expect(sums[1]!.parentElement).toHaveTextContent('1 000 ₽');
		expect(screen.getAllByText('К распределению')[0]!.parentElement).toHaveTextContent('0 ₽');
	});

	it('при фильтре по заказам объясняет, как вернуться к общим расходам', async () => {
		const onclearfilters = vi.fn();
		render(OrdersReport, {
			report: report(),
			groupBy: 'master',
			ongroupchange: vi.fn(),
			canCash: true,
			query: { brand: 'Марка' },
			onclearfilters
		});
		await fireEvent.click(screen.getByRole('button', { name: 'Показать все заказы' }));
		expect(onclearfilters).toHaveBeenCalledOnce();
	});

	it('отделяет повтор дефекта от гарантии и отмечает суммы, уже включённые в итог', () => {
		show(
			report({
				totals: totals({
					orders: 4,
					repeat_defects: 1,
					warranty_cases: 3,
					warranty_covered: 1,
					warranty_rejected: 1,
					warranty_no_fault: 1,
					warranty_costs: rub(230),
					warranty_extras: rub(120)
				})
			})
		);
		const section = screen.getByRole('region', { name: 'Повторные обращения' });
		expect(section).toHaveTextContent('Проверок гарантии');
		expect(section).toHaveTextContent('Повтор неисправности');
		expect(section).toHaveTextContent(formatMoney(rub(230)));
		expect(section).toHaveTextContent(formatMoney(rub(120)));
		expect(section).toHaveTextContent('уже включены');
	});
	it('the scrolling table is a named region the keyboard can reach', () => {
		show(report());
		const region = screen.getByRole('region', { name: /Итоги по группам/ });
		expect(region).toHaveAttribute('tabindex', '0');
		expect(within(region).getByRole('table', { name: 'Итоги по группам' })).toBeInTheDocument();
	});

	it('the table has the groups and the last row «Итого»', () => {
		show(report());
		const rows = within(screen.getByRole('table', { name: 'Итоги по группам' })).getAllByRole(
			'row'
		);
		// The header, two groups, the total.
		expect(rows).toHaveLength(4);
		expect(rows.slice(1).every((row) => row.tabIndex === 0)).toBe(true);
		expect(within(rows[1]!).getByText('Антон')).toBeInTheDocument();
		expect(within(rows[2]!).getByText('Без мастера')).toBeInTheDocument();
		expect(within(rows[3]!).getByText('Итого')).toBeInTheDocument();
		expect(within(rows[3]!).getByText(formatMoney(rub(1400)))).toBeInTheDocument();
	});

	it('an empty report says so and has no table', () => {
		show(
			report({
				totals: totals({
					orders: 0,
					without_repair: 0,
					revenue: 0,
					discounts: 0,
					costs: 0,
					profit: 0,
					master_pay: 0
				}),
				groups: [],
				timeline: []
			})
		);
		expect(screen.getByText('За этот период выданных заказов нет')).toBeInTheDocument();
		expect(screen.queryByRole('table')).toBeNull();
	});

	it('compares every group on the same revenue scale and leaves the total unplotted', () => {
		const groups = Array.from({ length: 12 }, (_, i) => ({
			key: String(i),
			label: `Мастер ${i + 1}`,
			totals: totals({ orders: 1, revenue: rub(1200 - i * 100) })
		}));
		show(report({ groups }));
		const bars = screen.getAllByRole('meter', { hidden: true }) as HTMLMeterElement[];
		expect(bars).toHaveLength(12);
		expect(bars[0]!.value).toBe(rub(1200));
		expect(bars[11]!.value).toBe(rub(100));
		expect(bars.every((bar) => bar.max === rub(1200))).toBe(true);
		// The table keeps all twelve, and the total.
		expect(
			within(screen.getByRole('table', { name: 'Итоги по группам' })).getAllByRole('row')
		).toHaveLength(14);
	});

	it('offers all five groupings in the comparison itself', async () => {
		const change = vi.fn();
		show(report(), 'source', change);
		const comparison = screen.getByRole('region', { name: 'Сравнение' });
		const choices = within(comparison).getByRole('radiogroup', { name: 'Группировать' });
		expect(within(choices).getAllByRole('radio')).toHaveLength(5);
		expect(within(choices).getByRole('radio', { name: 'Источники' })).toBeChecked();
		expect(within(comparison).getByRole('columnheader', { name: 'Источник' })).toBeVisible();
		await fireEvent.click(within(choices).getByRole('radio', { name: 'Типы устройств' }));
		expect(change).toHaveBeenCalledWith('device_type');
	});

	it('zero revenue displays its amount without filling a revenue bar', () => {
		show(report({ groups: [{ key: '1', label: 'Антон', totals: totals({ revenue: 0 }) }] }));
		const row = screen.getByRole('row', { name: /Антон/ });
		expect(within(row).getByText(formatMoney(0))).toBeVisible();
		expect(within(row).queryByRole('meter', { hidden: true })).toBeNull();
	});

	it('the time chart has the labels of days', () => {
		show(report());
		expect(screen.getByRole('img', { name: 'Динамика по дням' }).dataset.categories).toBe(
			'24.11|25.11'
		);
	});

	it('the time chart of months has «ноя 2026»', () => {
		show(report({ step: 'month', timeline: [{ start: '2026-11-01', totals: totals() }] }));
		expect(screen.getByRole('img', { name: 'Динамика по месяцам' }).dataset.categories).toBe(
			'ноя 2026'
		);
	});
});

it('отдельно показывает суммы уступок и соглашений о выкупе', () => {
	show(report({ totals: totals({ waiver: 50_000, buyout: 400_000 }) }));
	const tiles = screen.getByRole('group', { name: 'Итоги' });
	expect(tiles).toHaveTextContent(/Уступки\s*500 ₽/);
	expect(tiles).toHaveTextContent(/Согласовано к выплате\s*4 000 ₽/);
	expect(tiles).toHaveTextContent(/Выручка\s*1 400 ₽/);
});
