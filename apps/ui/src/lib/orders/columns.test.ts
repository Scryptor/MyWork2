import type { OrderListItem } from '$api/OrderListItem';
import type { Snippet } from 'svelte';
import { describe, expect, it } from 'vitest';
import { columnPrefsKey, loadColumnPrefs, saveColumnPrefs } from '#lib/ui/table/column-prefs.js';
import { ORDER_COLUMN_IDS, SORT_FIELD, orderColumns, type OrderColumnId } from './columns.js';

const cell = (() => {}) as unknown as Snippet<[OrderListItem]>;
const cells = Object.fromEntries(ORDER_COLUMN_IDS.map((id) => [id, cell])) as Record<
	OrderColumnId,
	Snippet<[OrderListItem]>
>;

describe('orderColumns', () => {
	const columns = orderColumns({ cells });

	it('поиск с пометками оставляет все девять колонок в видимой области при 1280×720', () => {
		const results = orderColumns({ cells, showPartnerNumbers: true });
		const visible = results.filter((c) => !c.hiddenByDefault);
		expect(visible.map((c) => c.id)).toEqual(
			columns.filter((c) => !c.hiddenByDefault).map((c) => c.id)
		);
		expect(visible[0]?.minWidth).toBeGreaterThanOrEqual(184);
		const required = visible.reduce((n, c) => n + (c.minWidth ?? c.width), 0);
		// В таблице 1040 пикселей, из них две кнопки по 36 и полоса прокрутки.
		expect(required).toBeLessThanOrEqual(950);
		expect(orderColumns({ cells })[0]?.width).toBe(64);
	});

	it('shows the main columns and hides the rest', () => {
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
			'barcode'
		]);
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

	it.each(['paid', 'remaining'])('%s is a hidden numeric column without sorting', (id) => {
		expect(columns.find((c) => c.id === id)).toMatchObject({
			align: 'end',
			width: id === 'paid' ? 120 : 192,
			hiddenByDefault: true,
			sortable: false
		});
	});

	it('sorts by the columns the server sorts by, and only those', () => {
		expect(SORT_FIELD).toEqual({
			id: 'id',
			received: 'received_at',
			client: 'client_name',
			device: 'brand',
			type: 'device_type',
			status: 'status',
			master: 'master',
			amount: 'final_price',
			issued: 'issued_at'
		});
		for (const c of columns) expect(!!c.sortable, c.id).toBe(c.id in SORT_FIELD);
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
			'Штрихкод'
		]);
		for (const c of columns) expect(c.cell).toBe(cell);
		expect(columns.find((c) => c.id === 'amount')?.align).toBe('end');
	});
});
