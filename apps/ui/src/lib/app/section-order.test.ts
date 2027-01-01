// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import type { Permission } from '$api/Permission';
import { readStorage } from '#lib/design/storage.js';
import { createSectionOrder } from './section-order.svelte.js';

vi.mock('$app/paths', () => ({ resolve: (p: string) => '/' + p }));
vi.mock('#lib/design/storage.js', () => ({
	readStorage: vi.fn(),
	writeStorage: vi.fn(),
	removeStorage: vi.fn()
}));
afterEach(() => vi.resetAllMocks());

const full = { can: () => true, cashSupported: true, labelsEnabled: true };
const limited = {
	can: (p: Permission) => p === 'reports_view' || p === 'cash_view',
	cashSupported: false,
	labelsEnabled: false
};
const ids = (items: { id: string }[]) => items.map((item) => item.id);

it('двигает видимые разделы и не меняет места скрытых правами или сервером', () => {
	const menu = createSectionOrder();
	const visible = menu.items(limited);
	expect(ids(visible)).toEqual(['orders', 'reports']);
	menu.move(visible, 1, -1);
	expect(ids(menu.items(limited))).toEqual(['reports', 'orders']);
	expect(ids(menu.items(full))).toEqual([
		'reports',
		'clients',
		'stock',
		'labels',
		'cash',
		'orders',
		'assignments'
	]);
	expect(menu.isDefault).toBe(false);
	menu.reset();
	expect(menu.isDefault).toBe(true);
	expect(ids(menu.items(limited))).toEqual(['orders', 'reports']);
});

it.each([
	['{', ['orders', 'clients', 'stock']],
	['null', ['orders', 'clients', 'stock']],
	['["clients","clients","missing",42,"stock"]', ['clients', 'stock', 'orders']]
] as const)('восстанавливает рабочее меню при записи %s', (raw, expected) => {
	vi.mocked(readStorage).mockReturnValue(raw);
	const menu = createSectionOrder();
	const access = {
		...limited,
		can: (p: Permission) => p === 'orders_create' || p === 'stock_view'
	};
	expect(ids(menu.items(access))).toEqual(expected);
});
