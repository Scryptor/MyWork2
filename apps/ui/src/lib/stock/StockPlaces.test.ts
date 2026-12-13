import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StockItem } from '$api/StockItem';
import { ApiError } from '#lib/api/client.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createStockEditor } from './editor.svelte.js';
import { place, rack, stockItem } from './places.test-helper.js';

const api = vi.hoisted(() => ({
	putStock: vi.fn(),
	saveStockBalance: vi.fn(),
	transferStock: vi.fn(),
	moveStock: vi.fn(),
	unplaceStock: vi.fn(),
	getStockItem: vi.fn(),
	updateStockItem: vi.fn(),
	listStock: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/app/context.svelte.js', async () => {
	const { POINTS } = await import('#lib/app/fixtures.test-helper.js');
	return { app: { points: [...POINTS, { ...POINTS[0], id: 3, name: 'Север' }], point: 1 } };
});

import Harness from './StockPlacesHarness.test-helper.svelte';

const racks = [rack(1, 'A', 1, 2), rack(2, 'B', 2, 4)];
const exceed = () =>
	new ApiError(422, 'validation', 'Столько нет', {
		code: 'validation',
		message: 'Столько нет',
		fields: [{ field: 'quantity', code: 'places_exceed', message: 'x' }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

const editorOf = (item: StockItem) =>
	createStockEditor(item, {
		api: { getStockItem: api.getStockItem, updateStockItem: api.updateStockItem }
	});

/** The server's answer: the same position a version on, with its places. */
const next = (item: StockItem, over: Partial<StockItem>): StockItem => ({
	...item,
	version: item.version + 1,
	...over
});

/** The one option the typed code leaves in the open list (the popup is not in the accessibility tree of jsdom). */
const option = () =>
	waitFor(() => {
		const el = document.querySelector('[data-combobox-item]');
		if (!el) throw new Error('no option');
		return el;
	});

beforeEach(() => {
	vi.clearAllMocks();
});
afterEach(() => {
	for (const t of toast.items) toast.dismiss(t.id);
});

describe('StockPlaces', () => {
	const splitItem = () =>
		stockItem({
			quantity: 8,
			unplaced: 5,
			places: [{ ...place('B-2-4', 3), service_point_id: 1 }],
			balances: [
				{ service_point_id: 1, quantity: 5, unplaced: 2, restock_threshold: 6 },
				{ service_point_id: 3, quantity: 2, unplaced: 2, restock_threshold: null },
				{ service_point_id: null, quantity: 1, unplaced: 1, restock_threshold: null }
			]
		});

	it('показывает остатки по точкам и отдельно без точки, не даёт править без права', () => {
		const ed = editorOf(splitItem());
		render(Harness, { editor: ed, racks, canEdit: false });
		const center = screen.getByRole('group', { name: 'Центр' });
		expect(center).toHaveTextContent('5 шт.');
		expect(center).toHaveTextContent('B-2-4 · 3 шт.');
		expect(center).toHaveTextContent('Не разложено: 2');
		expect(center).toHaveTextContent('Докупить при 6');
		expect(screen.getByRole('group', { name: 'Север' })).not.toHaveTextContent('B-2-4');
		expect(screen.getByRole('group', { name: 'Точка не указана' })).toHaveTextContent('1 шт.');
		expect(screen.queryByRole('button', { name: /Переместить|Остаток по точке/ })).toBeNull();
	});

	it('в ячейку кладёт только неразложенное из выбранной точки', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		const ed = editorOf(item);
		api.putStock.mockResolvedValue(next(item, {}));
		render(Harness, { editor: ed, racks: [{ ...racks[0]!, service_point_id: 1 }] });
		const group = screen.getByRole('group', { name: 'Север' });
		await ui.click(within(group).getByRole('button', { name: /^Положить/ }));
		const dialog = within(screen.getByRole('dialog'));
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toHaveValue('2');
		expect(dialog.queryByText(/Точка не указана/)).toBeNull();
		await ui.type(dialog.getByRole('combobox', { name: 'Ячейка' }), 'A-1');
		await ui.click(await option());
		expect(dialog.getByText('Север → Центр')).toBeInTheDocument();
		await ui.click(dialog.getByRole('button', { name: 'Положить' }));
		expect(api.putStock).toHaveBeenCalledWith(7, {
			place: { rack_id: 1, shelf: 1, cell: 1 },
			quantity: 2,
			service_point_id: 3
		});
	});

	it('пополняет пустую точку и сохраняет индивидуальный порог, не меняя общий', async () => {
		const ui = userEvent.setup();
		const item = stockItem({
			quantity: 0,
			unplaced: 0,
			balances: [{ service_point_id: 1, quantity: 0, unplaced: 0, restock_threshold: null }]
		});
		const ed = editorOf(item);
		api.saveStockBalance.mockResolvedValue(next(item, { quantity: 8, unplaced: 8 }));
		render(Harness, { editor: ed, racks: [] });
		expect(screen.getByText(/Чтобы пополнить запас/)).toBeInTheDocument();
		await ui.click(screen.getByRole('button', { name: 'Остаток по точке' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Остаток по точке' }));
		expect(dialog.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Центр');
		const input = dialog.getByRole('textbox', { name: 'Количество' });
		await ui.clear(input);
		await ui.type(input, '8');
		await ui.click(dialog.getByRole('checkbox', { name: 'Свой порог для этой точки' }));
		const threshold = dialog.getByRole('textbox', { name: 'Докупить при' });
		await ui.clear(threshold);
		await ui.type(threshold, '3');
		await ui.click(dialog.getByRole('button', { name: 'Сохранить' }));
		await waitFor(() =>
			expect(api.saveStockBalance).toHaveBeenCalledWith(7, {
				version: 1,
				service_point_id: 1,
				quantity: 8,
				restock_threshold: 3
			})
		);
		expect(ed.item.quantity).toBe(8);
		expect(ed.item.restock_threshold).toBe(2);
	});

	it('предлагает пополнить опустевшую точку, даже если на других есть детали', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		item.quantity -= 2;
		item.unplaced -= 2;
		item.balances[1] = { service_point_id: 3, quantity: 0, unplaced: 0, restock_threshold: null };
		render(Harness, { editor: editorOf(item), racks });
		const group = within(screen.getByRole('group', { name: 'Север' }));
		await ui.click(group.getByRole('button', { name: 'Пополнить' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Остаток по точке' }));
		expect(dialog.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Север');
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toHaveValue('0');
	});

	it('перемещает между точками, дождавшись автосохранения полей позиции', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		const ed = editorOf(item);
		api.updateStockItem.mockResolvedValue(next(item, { note: 'x' }));
		api.transferStock.mockResolvedValue(next(item, { version: 3 }));
		render(Harness, { editor: ed, racks });
		ed.autosave.commit('note', 'x');
		await ui.click(screen.getByRole('button', { name: 'Переместить' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Переместить между точками' }));
		expect(dialog.getByRole('combobox', { name: 'Откуда' })).toHaveTextContent('Центр');
		dialog.getByRole('combobox', { name: 'Куда' }).focus();
		await ui.keyboard('{Enter}');
		await ui.click(await screen.findByText('Север', { selector: '[role="option"]' }));
		const qty = dialog.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '4');
		expect(dialog.getByText(/из ячеек/)).toBeInTheDocument();
		await ui.click(dialog.getByRole('button', { name: 'Переместить' }));
		await waitFor(() =>
			expect(api.transferStock).toHaveBeenCalledWith(7, {
				version: 2,
				from: 1,
				to: 3,
				quantity: 4
			})
		);
		expect(ed.item.version).toBe(3);
	});

	it('при конфликте обновляет остаток и не повторяет перемещение без подтверждения', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		const ed = editorOf(item);
		api.transferStock.mockRejectedValue(new ApiError(409, 'conflict', 'Запись изменена', null));
		api.getStockItem.mockResolvedValue(next(item, {}));
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: 'Переместить' }));
		const dialog = within(await screen.findByRole('dialog'));
		dialog.getByRole('combobox', { name: 'Куда' }).focus();
		await ui.keyboard('{Enter}');
		await ui.click(await screen.findByText('Север', { selector: '[role="option"]' }));
		await ui.click(dialog.getByRole('button', { name: 'Переместить' }));
		expect(await dialog.findByRole('alert')).toHaveTextContent(/Позиция изменилась/);
		expect(dialog.getByRole('button', { name: 'Переместить' })).toBeDisabled();
		expect(api.transferStock).toHaveBeenCalledTimes(1);
		expect(ed.item.version).toBe(2);
	});

	it('lists places and the unplaced rest', () => {
		const ed = editorOf(stockItem({ quantity: 5, places: [place('B-2-4', 3)], unplaced: 2 }));
		render(Harness, { editor: ed, racks });
		expect(screen.getByText('B-2-4 · 3 шт.')).toBeInTheDocument();
		expect(screen.getByText('Не разложено: 2')).toBeInTheDocument();
		expect(screen.getByRole('button', { name: /^Положить…/ })).toBeInTheDocument();
		expect(screen.getByRole('button', { name: /^Переложить…/ })).toBeInTheDocument();
		expect(screen.getByRole('button', { name: /^Убрать из ячейки/ })).toBeInTheDocument();
	});

	it('says where racks are made when there are none', () => {
		const ed = editorOf(stockItem());
		render(Harness, { editor: ed, racks: [] });
		expect(screen.getByText('Шкафы и ячейки задаются на вкладке «Карта»')).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: /^Положить…/ })).not.toBeInTheDocument();
	});

	it('puts into a cell through the editor, after what was typed is saved', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ unplaced: 5 });
		const ed = editorOf(item);
		api.updateStockItem.mockResolvedValue(next(item, { note: 'x' }));
		api.putStock.mockResolvedValue(
			next(next(item, { note: 'x' }), { places: [place('B-2-4', 2)], unplaced: 3 })
		);
		render(Harness, { editor: ed, racks });
		ed.autosave.commit('note', 'x');
		await ui.click(screen.getByRole('button', { name: /^Положить…/ }));
		const dialog = screen.getByRole('dialog', { name: 'Положить в ячейку' });
		await ui.type(within(dialog).getByRole('combobox', { name: 'Ячейка' }), 'B-2-4');
		await ui.click(await option());
		const qty = within(dialog).getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '2');
		await ui.click(within(dialog).getByRole('button', { name: 'Положить' }));
		await waitFor(() => expect(api.putStock).toHaveBeenCalled());
		expect(api.putStock).toHaveBeenCalledWith(7, {
			place: { rack_id: 2, shelf: 2, cell: 4 },
			quantity: 2,
			service_point_id: 0
		});
		expect(api.updateStockItem.mock.invocationCallOrder[0]).toBeLessThan(
			api.putStock.mock.invocationCallOrder[0]!
		);
		await waitFor(() => expect(screen.getByTestId('unplaced')).toHaveTextContent('3'));
		expect(screen.getByText('B-2-4 · 2 шт.')).toBeInTheDocument();
		await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
	});

	it('moves and unplaces', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ quantity: 3, places: [place('B-2-4', 3)], unplaced: 0 });
		const ed = editorOf(item);
		api.moveStock.mockResolvedValue(
			next(item, { places: [place('A-1', 3, 1, 1, 1)], unplaced: 0 })
		);
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: /^Переложить…/ }));
		const dialog = screen.getByRole('dialog', { name: 'Переложить в другую ячейку' });
		const cell = within(dialog).getByRole('combobox', { name: 'Ячейка' });
		await ui.type(cell, 'B-2-4');
		// The cell it lies in is not offered.
		expect(document.querySelector('[data-combobox-item]')).toBeNull();
		await ui.clear(cell);
		await ui.type(cell, 'A-1');
		await ui.click(await option());
		await ui.click(within(dialog).getByRole('button', { name: 'Переложить' }));
		await waitFor(() => expect(api.moveStock).toHaveBeenCalled());
		expect(api.moveStock).toHaveBeenCalledWith(7, {
			from: { rack_id: 2, shelf: 2, cell: 4 },
			to: { rack_id: 1, shelf: 1, cell: 1 },
			quantity: 3
		});
		expect(await screen.findByText('A-1 · 3 шт.')).toBeInTheDocument();
		await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

		api.unplaceStock.mockResolvedValue(next(ed.item, { places: [], unplaced: 3 }));
		await ui.click(screen.getByRole('button', { name: /^Убрать из ячейки/ }));
		await waitFor(() =>
			expect(api.unplaceStock).toHaveBeenCalledWith(7, { rack_id: 1, shelf: 1, cell: 1 })
		);
		expect(await screen.findByText('Не разложено: 3')).toBeInTheDocument();
	});

	it('explains places_exceed with the reloaded quantity', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ unplaced: 5 });
		const ed = editorOf(item);
		api.putStock.mockRejectedValue(exceed());
		// Someone laid four units elsewhere meanwhile.
		api.getStockItem.mockResolvedValue(
			next(item, { places: [place('A-1', 4, 1, 1, 1)], unplaced: 1 })
		);
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: /^Положить…/ }));
		const dialog = screen.getByRole('dialog', { name: 'Положить в ячейку' });
		await ui.type(within(dialog).getByRole('combobox', { name: 'Ячейка' }), 'B-2-4');
		await ui.click(await option());
		await ui.click(within(dialog).getByRole('button', { name: 'Положить' }));
		expect(await within(dialog).findByText('Столько нет — не разложено 1 шт.')).toBeInTheDocument();
		expect(api.getStockItem).toHaveBeenCalledWith(7);
		expect(screen.getByTestId('unplaced')).toHaveTextContent('1');
	});

	it('hides actions without stock_edit', () => {
		const ed = editorOf(stockItem({ places: [place('B-2-4', 3)], unplaced: 2 }));
		render(Harness, { editor: ed, racks, canEdit: false });
		expect(screen.getByText('B-2-4 · 3 шт.')).toBeInTheDocument();
		expect(screen.getByText('Не разложено: 2')).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: /Положить|Переложить|Убрать/ })).toBeNull();
	});
});
