import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { place, rack, stockItem } from '../places.test-helper.js';

const api = vi.hoisted(() => ({ listStock: vi.fn(), putStock: vi.fn(), getStockItem: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);
const print = vi.hoisted(() => ({ openPreview: vi.fn() }));
vi.mock('#lib/print/print.svelte.js', () => print);

import Harness from './CellPanelHarness.test-helper.svelte';

const racks = [rack(2, 'B', 2, 4)];
const here = stockItem({ id: 7, places: [place('B-2-4', 3)], unplaced: 2 });
const spare = stockItem({ id: 9, display_name: 'Батарея iPhone', unplaced: 4 });

beforeEach(() => {
	vi.clearAllMocks();
	api.listStock.mockImplementation(async (q: { place?: string }) =>
		q.place
			? { items: [here], total: 1, place: 'B-2-4' }
			: { items: [spare], total: 1, place: null }
	);
});

describe('CellPanel', () => {
	it('lists what lies in the cell', async () => {
		const onopenitem = vi.fn();
		render(Harness, { racks, onopenitem });
		expect(screen.getByRole('dialog', { name: 'Ячейка B-2-4' })).toBeInTheDocument();
		const row = await screen.findByRole('button', { name: /Дисплей iPhone/ });
		expect(row).toHaveTextContent('3 шт.');
		expect(api.listStock).toHaveBeenCalledWith(
			expect.objectContaining({ place: 'B-2-4', limit: 100 }),
			expect.any(AbortSignal)
		);
		await userEvent.click(row);
		expect(onopenitem).toHaveBeenCalledWith(7);
	});

	it('фоновое обновление карты не убирает строки ячейки', async () => {
		const target = { ref: { rack_id: 2, shelf: 2, cell: 4 }, code: 'B-2-4' };
		const { rerender } = render(Harness, { props: { racks, target } });
		const row = await screen.findByRole('button', { name: /Дисплей iPhone/ });
		row.focus();
		api.listStock.mockReturnValue(new Promise(() => {}));
		await rerender({ target: { ...target } });
		expect(api.listStock).toHaveBeenCalledTimes(2);
		expect(row).toHaveFocus();
		await rerender({ target: { ref: { ...target.ref, cell: 3 }, code: 'B-2-3' } });
		expect(row).not.toBeInTheDocument();
		expect(api.listStock.mock.calls[1]![1].aborted).toBe(true);
	});

	it('догружает позиции ячейки и повторяет прерванную страницу', async () => {
		const rows = Array.from({ length: 201 }, (_, i) => ({
			...here,
			id: i + 1,
			display_name: 'Позиция ' + (i + 1)
		}));
		api.listStock.mockImplementation(async ({ limit, offset = 0 }) => ({
			items: rows.slice(offset, offset + limit),
			total: rows.length
		}));
		render(Harness, { racks });
		await screen.findByText('Позиция 100');
		expect(screen.queryByText('Позиция 101')).toBeNull();
		const more = () => screen.getByRole('button', { name: 'Показать ещё' });
		api.listStock.mockRejectedValueOnce(new Error());
		await userEvent.click(more());
		expect(screen.getByText('Позиция 100')).toBeVisible();
		await userEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
		expect(await screen.findByText('Позиция 200')).toBeVisible();
		await userEvent.click(more());
		expect(await screen.findByText('Позиция 201')).toBeVisible();
		expect(screen.queryByRole('button', { name: 'Показать ещё' })).toBeNull();
	});

	it('после сбоя содержимое ячейки можно запросить снова', async () => {
		api.listStock.mockRejectedValueOnce(new Error());
		render(Harness, { racks });
		await userEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
		expect(await screen.findByText(here.display_name)).toBeVisible();
	});

	it('says so when the cell is empty', async () => {
		api.listStock.mockResolvedValue({ items: [], total: 0, place: 'B-2-4' });
		render(Harness, { racks });
		expect(await screen.findByText('В ячейке пусто')).toBeInTheDocument();
	});

	it('puts a chosen position here', async () => {
		const ui = userEvent.setup();
		const onchanged = vi.fn();
		api.putStock.mockResolvedValue(here);
		render(Harness, { racks, onchanged });
		await screen.findByRole('button', { name: /Дисплей iPhone/ });
		await ui.click(screen.getByRole('button', { name: 'Положить сюда…' }));
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'бат');
		await ui.click(
			await waitFor(() => {
				const el = document.querySelector('[data-combobox-item]');
				if (!el) throw new Error('no option');
				return el;
			})
		);
		const before = api.listStock.mock.calls.filter(([q]) => q.place).length;
		await ui.click(screen.getByRole('button', { name: 'Положить' }));
		await waitFor(() =>
			expect(api.putStock).toHaveBeenCalledWith(9, {
				version: 1,
				place: { rack_id: 2, shelf: 2, cell: 4 },
				quantity: 4,
				service_point_id: 0
			})
		);
		await waitFor(() => expect(onchanged).toHaveBeenCalled());
		expect(api.listStock.mock.calls.filter(([q]) => q.place).length).toBe(before + 1);
	});

	it('hides «Положить сюда…» without the right to edit', async () => {
		render(Harness, { racks, canEdit: false });
		await screen.findByRole('button', { name: /Дисплей iPhone/ });
		expect(screen.queryByRole('button', { name: 'Положить сюда…' })).toBeNull();
	});

	it('prints the sticker of the cell', async () => {
		render(Harness, { racks });
		await userEvent.click(screen.getByRole('button', { name: 'Печать наклейки' }));
		expect(print.openPreview).toHaveBeenCalledWith('cell_sticker', {
			rackId: 2,
			shelf: 2,
			cell: 4,
			code: 'B-2-4'
		});
	});
});

it('из ячейки с выкупом можно открыть заказ даже без товарных позиций', async () => {
	api.listStock.mockResolvedValue({ items: [], total: 0, place: 'B-2-4' });
	const occupied = rack(2, 'B', 2, 4);
	occupied.cells.at(-1)!.buyouts = [21];
	render(Harness, { racks: [occupied] });
	expect(await screen.findByRole('link', { name: /Выкуп.*№ 21/ })).toHaveAttribute(
		'href',
		'/orders/21'
	);
	expect(screen.queryByText('В ячейке пусто')).toBeNull();
});
