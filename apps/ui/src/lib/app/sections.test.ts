// @vitest-environment node
import { expect, it, vi } from 'vitest';
import type { Permission } from '$api/Permission';
import { programSections } from './sections.js';

vi.mock('$app/paths', () => ({ resolve: (p: string) => '/' + p }));

function ids(permissions: Permission[], cash = true) {
	return programSections((p) => permissions.includes(p), cash).map((item) => item.id);
}

it('показывает отчёты только с правом на них', () => {
	expect(ids([])).toEqual(['orders']);
	expect(ids(['reports_view'])).toEqual(['orders', 'reports']);
});

it('показывает кассу, когда есть и право, и поддержка сервера', () => {
	expect(ids(['cash_view'], false)).toEqual(['orders']);
	expect(ids(['cash_view'])).toEqual(['orders', 'cash']);
});

it('приём разрешает открыть клиентов, разделы сохраняют порядок и адреса', () => {
	expect(ids(['orders_create'])).toEqual(['orders', 'clients']);
	expect(programSections(() => true, true).map((item) => item.href)).toEqual([
		'/orders',
		'/clients',
		'/stock',
		'/cash',
		'/reports',
		'/assignments'
	]);
});
it('добавляет этикетки рядом со складом только после включения и с правами', () => {
	const names = (perms: Permission[], enabled: boolean) =>
		programSections((p) => perms.includes(p), true, enabled).map((s) => s.id);
	expect(names(['labels_manage'], false)).toEqual(['orders']);
	expect(names(['stock_view'], true)).toEqual(['orders', 'stock']);
	expect(names(['labels_manage'], true)).toEqual(['orders', 'labels']);
	expect(names(['labels_print', 'stock_view', 'cash_view'], true)).toEqual([
		'orders',
		'stock',
		'labels',
		'cash'
	]);
});
