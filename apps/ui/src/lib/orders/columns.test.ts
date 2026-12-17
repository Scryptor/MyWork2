import type { OrderListItem } from '$api/OrderListItem';
import type { Permission } from '$api/Permission';
import type { Snippet } from 'svelte';
import { describe, expect, it } from 'vitest';
import { columnPrefsKey, loadColumnPrefs, saveColumnPrefs } from '#lib/ui/table/column-prefs.js';
import { ORDER_COLUMN_IDS, SORT_FIELD, orderColumns, type OrderColumnId } from './columns.js';

const cell = (() => {}) as unknown as Snippet<[OrderListItem]>;
const cells = Object.fromEntries(ORDER_COLUMN_IDS.map((id) => [id, cell])) as Record<
	OrderColumnId,
	Snippet<[OrderListItem]>
>;
const context = {
	cells,
	detailCell: cell,
	permissions: ['clients_view', 'reports_view', 'stock_view'] as Permission[]
};
const extra = [
	'brand',
	'model',
	'color',
	'device_condition',
	'completeness',
	'client_address',
	'client_source',
	'work_done',
	'internal_comment',
	'warranty',
	'estimate',
	'final_price',
	'discount',
	'urgency_fee',
	'need_parts',
	'extra_costs',
	'parts_cost',
	'costs',
	'profit',
	'master_pay',
	'prepaid_on',
	'last_payment_on',
	'payment_method',
	'storage',
	'pickup_point',
	'repair_days',
	'status_days',
	'partner_order_number',
	'client_part',
	'warranty_state',
	'updated_at'
];

describe('orderColumns', () => {
	const columns = orderColumns(context);

	it('поиск с пометками оставляет все девять колонок в видимой области при 1280×720', () => {
		const results = orderColumns({ ...context, showPartnerNumbers: true });
		const visible = results.filter((c) => !c.hiddenByDefault);
		expect(visible.map((c) => c.id)).toEqual(
			columns.filter((c) => !c.hiddenByDefault).map((c) => c.id)
		);
		expect(visible[0]?.minWidth).toBeGreaterThanOrEqual(184);
		const required = visible.reduce((n, c) => n + (c.minWidth ?? c.width), 0);
		// В таблице 1040 пикселей, из них две кнопки по 36 и полоса прокрутки.
		expect(required).toBeLessThanOrEqual(950);
		expect(orderColumns(context)[0]?.width).toBe(64);
	});

	it('shows the main columns and hides the rest', () => {
		expect(columns).toHaveLength(51);
		expect(columns.filter((c) => !c.hiddenByDefault).map((c) => c.id)).toEqual([
			'id',
			'received',
			'client',
			'device',
			'malfunction',
			'status',
			'master',
			'amount',
			'flags'
		]);
		expect(columns.filter((c) => c.hiddenByDefault).map((c) => c.id)).toEqual([
			'receiver',
			'issuer',
			'phone',
			'type',
			'serial',
			'point',
			'issued',
			'prepayment',
			'paid',
			'remaining',
			'barcode',
			...extra
		]);
	});

	it('показывает сведения о клиентах и отчётные суммы только с соответствующими правами', () => {
		const ids = (...permissions: Permission[]) =>
			orderColumns({ ...context, permissions }).map((column) => column.id);
		const clients = ['client_address', 'client_source'];
		const reports = ['profit', 'master_pay'];
		const except = (...keys: string[]) =>
			columns.map((c) => c.id).filter((id) => !keys.includes(id));
		expect(ids()).toHaveLength(46);
		expect(ids()).toEqual(except(...clients, ...reports, 'storage'));
		for (const right of ['clients_view', 'orders_create'] as const) {
			expect(ids(right)).toEqual(except(...reports, 'storage'));
		}
		expect(ids('reports_view')).toEqual(except(...clients, 'storage'));
		expect(ids('stock_view')).toEqual(except(...clients, ...reports));
	});

	it('по обе стороны от мастера можно включить приёмщика и выдающего', () => {
		const ids = columns.map((c) => c.id);
		const i = ids.indexOf('master');
		expect(ids.slice(i - 1, i + 2)).toEqual(['receiver', 'master', 'issuer']);
		expect(columns[i - 1]?.flex).toBe(true);
		expect(columns[i + 1]?.flex).toBe(true);
	});

	it('встраивает новые колонки в старый вид рядом с мастером, сохраняя ручной порядок', () => {
		const key = 'orders';
		try {
			saveColumnPrefs(key, {
				order: ['device', 'master', 'id'],
				hidden: ['id'],
				widths: { master: 142 }
			});
			const upgraded = loadColumnPrefs(key, columns);
			expect(upgraded.order.slice(0, 5)).toEqual(['device', 'receiver', 'master', 'issuer', 'id']);
			expect(upgraded.hidden).toEqual(expect.arrayContaining(['id', 'receiver', 'issuer']));
			expect(upgraded.widths.master).toBe(142);
			const order = ['issuer', 'id', 'master', 'receiver', 'device'];
			saveColumnPrefs(key, { ...upgraded, order });
			expect(loadColumnPrefs(key, columns).order.slice(0, 5)).toEqual(order);
		} finally {
			localStorage.removeItem(columnPrefsKey(key));
		}
	});

	it.each(['paid', 'remaining'])('%s is a hidden sortable numeric column', (id) => {
		expect(columns.find((c) => c.id === id)).toMatchObject({
			align: 'end',
			width: id === 'paid' ? 120 : 192,
			hiddenByDefault: true,
			sortable: true
		});
	});

	it('sorts by the columns the server sorts by, and only those', () => {
		const aliases: Record<string, string> = {
			received: 'received_at',
			client: 'client_name',
			type: 'device_type',
			issued: 'issued_at'
		};
		for (const c of columns) {
			expect(c.sortable, c.id).toBe(true);
			expect(SORT_FIELD[c.id as OrderColumnId]).toBe(aliases[c.id] ?? c.id);
		}
	});

	it('headers are in Russian, every column has its cell', () => {
		expect(columns.map((c) => c.header)).toEqual([
			'№',
			'Принят',
			'Клиент',
			'Устройство',
			'Неисправность',
			'Статус',
			'Приёмщик',
			'Мастер',
			'Выдал',
			'Сумма',
			'Отметки',
			'Телефон',
			'Тип',
			'Серийный/IMEI',
			'Точка',
			'Выдан',
			'Предоплата',
			'Оплачено',
			'Остаток',
			'Штрихкод',
			'Бренд',
			'Модель',
			'Цвет',
			'Внешнее состояние',
			'Комплектность',
			'Адрес клиента',
			'Источник клиента',
			'Выполненные работы',
			'Внутренний комментарий',
			'Гарантия',
			'Предварительная оценка',
			'Базовая цена',
			'Скидка',
			'Наценка за срочность',
			'Заказать запчасть',
			'Расходы сервиса',
			'Запчасти',
			'Себестоимость',
			'Прибыль',
			'Начислено мастеру',
			'Дата последней предоплаты',
			'Дата последнего платежа',
			'Способ последнего платежа',
			'Место устройства',
			'Точка выдачи',
			'Дней в ремонте',
			'Дней в статусе',
			'Номер заказа партнёра',
			'Запчасть клиента',
			'Решение по гарантии',
			'Изменён'
		]);
		for (const c of columns) expect(c.cell).toBe(cell);
		expect(columns.find((c) => c.id === 'amount')?.align).toBe('end');
	});
});
