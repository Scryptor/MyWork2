import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { ApiError } from '#lib/api/client.js';
import { stockItem } from './places.test-helper.js';

const api = vi.hoisted(() => ({ listStock: vi.fn(), assignStockPoint: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);
import StockPointAssignmentDialog from './StockPointAssignmentDialog.svelte';

const item = (id: number, version: number) =>
	stockItem({
		id,
		version,
		display_name: 'Матрица ' + id,
		balances: [
			{ service_point_id: null, quantity: 4, unplaced: 2, restock_threshold: null },
			{ service_point_id: 1, quantity: 1, unplaced: 1, restock_threshold: null }
		]
	});
const props = () => ({
	points: POINTS,
	query: { category_id: 20, query: 'Матрица' },
	onsaved: vi.fn(),
	onclose: vi.fn()
});
beforeEach(() => {
	vi.resetAllMocks();
	api.listStock.mockResolvedValue({ items: [item(7, 3), item(8, 5)], total: 2, place: null });
});

it('назначает только подтверждённые свободные остатки выделенных позиций', async () => {
	const ui = userEvent.setup();
	const p = props();
	render(StockPointAssignmentDialog, p);
	const first = await screen.findByRole('checkbox', { name: /Матрица 7/ });
	expect(first).not.toBeChecked();
	expect(api.listStock).toHaveBeenCalledWith(
		expect.objectContaining({
			category_id: 20,
			query: 'Матрица',
			service_point_id: 0,
			unplaced_only: true
		}),
		expect.any(AbortSignal)
	);
	await ui.click(first);
	const point = screen.getByRole('combobox', { name: 'Куда назначить' });
	expect(point).toHaveTextContent('Центр');
	expect(api.assignStockPoint).not.toHaveBeenCalled();
	await ui.click(screen.getByRole('button', { name: 'Назначить 2 шт.' }));
	expect(api.assignStockPoint).toHaveBeenCalledWith({
		service_point_id: 1,
		items: [{ id: 7, version: 3 }]
	});
	expect(p.onsaved).toHaveBeenCalled();
});

it('при смене версии дожидается нового подтверждения всей группы', async () => {
	const ui = userEvent.setup();
	const p = props();
	api.assignStockPoint.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Изменено', null));
	render(StockPointAssignmentDialog, p);
	await ui.click(await screen.findByRole('checkbox', { name: /Выбрать все/ }));
	await ui.click(screen.getByRole('button', { name: 'Назначить 4 шт.' }));
	expect(p.onsaved).not.toHaveBeenCalled();
	api.listStock.mockResolvedValueOnce({ items: [item(8, 6)], total: 1, place: null });
	await ui.click(await screen.findByRole('button', { name: 'Обновить список' }));
	expect(await screen.findByRole('checkbox', { name: /Матрица 8/ })).not.toBeChecked();
	await waitFor(() => expect(screen.queryByRole('checkbox', { name: /Матрица 7/ })).toBeNull());
	expect(api.assignStockPoint).toHaveBeenCalledTimes(1);
});

it('обрыв следующей страницы не сбрасывает отметки', async () => {
	api.listStock
		.mockResolvedValueOnce({ items: [item(7, 3)], total: 2 })
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Связь прервалась', null))
		.mockResolvedValueOnce({ items: [item(8, 5)], total: 2 });
	render(StockPointAssignmentDialog, props());
	await userEvent.click(await screen.findByRole('checkbox', { name: /Матрица 7/ }));
	await userEvent.click(screen.getByRole('button', { name: 'Показать ещё' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Связь прервалась');
	expect(screen.getByRole('checkbox', { name: /Матрица 7/ })).toBeChecked();
	expect(screen.getByRole('button', { name: 'Назначить 2 шт.' })).toBeEnabled();
	await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(await screen.findByRole('checkbox', { name: /Матрица 8/ })).not.toBeChecked();
	expect(screen.getByRole('checkbox', { name: /Матрица 7/ })).toBeChecked();
	expect(api.listStock.mock.lastCall?.[0]).toMatchObject({ offset: 1 });
});

it('после потери ответа отметки остаются', async () => {
	const p = props();
	api.assignStockPoint
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
		.mockResolvedValueOnce(undefined);
	render(StockPointAssignmentDialog, p);
	await userEvent.click(await screen.findByRole('checkbox', { name: /Матрица 7/ }));
	await userEvent.click(screen.getByRole('button', { name: 'Назначить 2 шт.' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Нет связи');
	expect(screen.getByRole('checkbox', { name: /Матрица 7/ })).toBeChecked();
	await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(api.assignStockPoint).toHaveBeenCalledTimes(2);
	expect(api.assignStockPoint.mock.calls[1]).toEqual(api.assignStockPoint.mock.calls[0]);
	expect(api.listStock).toHaveBeenCalledOnce();
	expect(p.onsaved).toHaveBeenCalledOnce();
});
