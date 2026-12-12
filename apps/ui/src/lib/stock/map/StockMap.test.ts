import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { rack } from '../places.test-helper.js';

const api = vi.hoisted(() => ({
	deleteStockRack: vi.fn(),
	listStockRacks: vi.fn(),
	listStock: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/order-events.js', () => ({ watchListChanges: () => () => {} }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		point: null,
		points: [
			{ id: 1, name: 'Центр', archived: false },
			{ id: 2, name: 'Север', archived: true }
		]
	}
}));
vi.mock('#lib/print/print.svelte.js', () => ({ openPreview: vi.fn() }));
import StockMap from './StockMapHarness.test-helper.svelte';

const current = { ...rack(1, 'A', 1, 2), service_point_id: 1 };
const other = { ...rack(2, 'B', 1, 2), service_point_id: 2 };
const props = () => ({
	query: { restock: true },
	point: 1,
	cell: { rack_id: 2, shelf: 1, cell: 2 },
	canEdit: false,
	onpoint: vi.fn(),
	oncell: vi.fn(),
	onopenitem: vi.fn()
});

it('по ссылке открывает нужную точку и показывает в ячейке только позиции ниже порога', async () => {
	api.listStockRacks.mockResolvedValue([current, other]);
	api.listStock.mockResolvedValue({ items: [], total: 0, place: 'B-2' });
	render(StockMap, props());
	expect(await screen.findByRole('dialog', { name: 'Ячейка B-2' })).toBeInTheDocument();
	expect(
		screen.getByText('Север (в архиве)').closest('label')?.querySelector('input')
	).toBeChecked();
	await waitFor(() =>
		expect(api.listStock).toHaveBeenCalledWith(
			expect.objectContaining({ place: 'B-2', restock: true })
		)
	);
	expect(await screen.findByText('В ячейке нет позиций для закупки')).toBeInTheDocument();
});

it('если ячейка из ссылки исчезла, карта остаётся и объясняет, что произошло', async () => {
	api.listStockRacks.mockResolvedValue([current]);
	render(StockMap, props());
	expect(await screen.findByText('Ячейки из ссылки больше нет')).toBeInTheDocument();
	expect(screen.getByRole('group', { name: 'Ячейки шкафа A' })).toBeInTheDocument();
	expect(screen.queryByRole('dialog')).toBeNull();
});

it('удаление последнего шкафа сбрасывает режим расстановки', async () => {
	const ui = userEvent.setup();
	api.listStockRacks
		.mockResolvedValueOnce([current])
		.mockResolvedValueOnce([])
		.mockResolvedValueOnce([current]);
	const { rerender } = render(StockMap, { ...props(), cell: null, canEdit: true });
	await ui.click(await screen.findByRole('switch', { name: 'Изменить расстановку' }));
	await ui.click(screen.getByRole('button', { name: 'Удалить: шкаф A' }));
	await ui.click(await screen.findByRole('button', { name: 'Удалить' }));
	expect(await screen.findByText('Шкафов пока нет')).toBeInTheDocument();
	expect(screen.queryByRole('switch', { name: 'Изменить расстановку' })).toBeNull();
	await rerender({ query: {} });
	expect(await screen.findByRole('switch', { name: 'Изменить расстановку' })).not.toBeChecked();
});
