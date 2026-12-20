import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { deletedItem, stockItem } from './places.test-helper.js';

const api = vi.hoisted(() => ({ listStock: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/app/context.svelte.js', async () => {
	const { POINTS } = await import('#lib/app/fixtures.test-helper.js');
	return { app: { points: POINTS } };
});

import Harness from './PlaceDialogHarness.test-helper.svelte';

beforeEach(() => vi.clearAllMocks());

describe('PlaceDialog of a cell', () => {
	it('показывает причину отказа, когда позицию уже удалили', async () => {
		const ui = userEvent.setup();
		api.listStock.mockResolvedValue({ items: [stockItem()], total: 1, place: null });
		render(Harness, { onsubmit: vi.fn().mockRejectedValue(deletedItem()), reload: vi.fn() });
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'диспл');
		await ui.click(await screen.findByText(/Дисплей iPhone/));
		await ui.click(screen.getByRole('button', { name: 'Положить' }));
		expect(await screen.findByText(/Запись удалена/)).toBeVisible();
		expect(screen.queryByText(/Проверьте введённые данные/)).toBeNull();
	});

	it('при обрыве связи перечитывает позицию без автоматического повтора', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		api.listStock.mockResolvedValue({ items: [item], total: 1, place: null });
		const fresh = stockItem({ version: 2, quantity: 3, unplaced: 3 });
		const reload = vi.fn().mockResolvedValue(fresh);
		const onsubmit = vi
			.fn()
			.mockRejectedValueOnce(new ApiError(0, 'network', 'Обрыв связи', null))
			.mockResolvedValue(undefined);
		render(Harness, { onsubmit, reload });
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'диспл');
		await ui.click(await screen.findByText(/Дисплей iPhone/));
		const put = screen.getByRole('button', { name: 'Положить' });
		await ui.click(put);
		expect(await screen.findByText(/Сервер не подтвердил перемещение/)).toBeVisible();
		expect(onsubmit).toHaveBeenCalledTimes(1);
		expect(reload).toHaveBeenCalledWith(7);
		expect(screen.getByRole('textbox', { name: 'Количество' })).toHaveValue('3');
		await ui.click(put);
		expect(onsubmit).toHaveBeenLastCalledWith(fresh, { rack_id: 2, shelf: 2, cell: 4 }, 3, 0);
	});

	it('убирает прежнюю ошибку поиска после успешного ответа', async () => {
		const ui = userEvent.setup();
		api.listStock
			.mockRejectedValueOnce(new Error('Ошибка'))
			.mockResolvedValue({ items: [stockItem()], total: 1, place: null });
		render(Harness, { onsubmit: vi.fn(), reload: vi.fn() });
		expect(await screen.findByText('Не удалось найти позиции')).toBeVisible();
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'диспл');
		expect(await screen.findByText(/Дисплей iPhone/)).toBeInTheDocument();
		expect(screen.queryByText('Не удалось найти позиции')).toBeNull();
	});

	it('пустое количество и Enter не перемещают весь остаток', async () => {
		const ui = userEvent.setup();
		const position = stockItem({
			quantity: 12,
			unplaced: 12,
			balances: [{ service_point_id: null, quantity: 12, unplaced: 12, restock_threshold: null }]
		});
		api.listStock.mockResolvedValue({ items: [position], total: 1, place: null });
		const onsubmit = vi.fn().mockResolvedValue(undefined);
		render(Harness, { onsubmit, reload: vi.fn() });
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'диспл');
		await ui.click(await screen.findByText(/Дисплей iPhone/));
		const field = screen.getByRole('textbox', { name: 'Количество' });
		expect(field).toHaveValue('12');
		await ui.clear(field);
		await ui.keyboard('{Enter}{Control>}{Enter}{/Control}');
		expect(onsubmit).not.toHaveBeenCalled();
		expect(screen.getByRole('button', { name: 'Положить' })).toBeDisabled();
		expect(field).toHaveAttribute('aria-invalid', 'true');
	});

	it('для двух остатков без ячеек требует явно выбрать точку-источник', async () => {
		const ui = userEvent.setup();
		const item = stockItem({
			balances: [
				{ service_point_id: 1, quantity: 3, unplaced: 3, restock_threshold: null },
				{ service_point_id: null, quantity: 2, unplaced: 2, restock_threshold: null }
			]
		});
		api.listStock.mockResolvedValue({ items: [item], total: 1, place: null });
		const onsubmit = vi.fn().mockResolvedValue(undefined);
		render(Harness, { onsubmit, reload: vi.fn() });
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'диспл');
		await ui.click(await screen.findByText(/Дисплей iPhone/));
		const put = screen.getByRole('button', { name: 'Положить' });
		expect(put).toBeDisabled();
		screen.getByRole('combobox', { name: 'Откуда' }).focus();
		await ui.keyboard('{Enter}');
		await ui.click(await screen.findByText(/Центр · 3 шт./));
		expect(screen.getByRole('textbox', { name: 'Количество' })).toHaveValue('3');
		await ui.click(put);
		expect(onsubmit).toHaveBeenCalledWith(item, { rack_id: 2, shelf: 2, cell: 4 }, 3, 1);
	});

	it('finds a position with something unplaced and lays it into the given cell', async () => {
		const ui = userEvent.setup();
		api.listStock.mockResolvedValue({
			items: [
				stockItem({
					id: 9,
					quantity: 4,
					unplaced: 4,
					balances: [{ service_point_id: null, quantity: 4, unplaced: 4, restock_threshold: null }]
				}),
				stockItem({ id: 10, unplaced: 0 })
			],
			total: 2,
			place: null
		});
		const onsubmit = vi.fn().mockResolvedValue(undefined);
		render(Harness, { onsubmit, reload: vi.fn() });
		expect(screen.getByRole('dialog', { name: 'Положить в ячейку B-2-4' })).toBeInTheDocument();
		await ui.type(screen.getByRole('combobox', { name: 'Позиция' }), 'диспл');
		await waitFor(() =>
			expect(api.listStock).toHaveBeenCalledWith({
				query: 'диспл',
				as_text: true,
				unplaced_only: true,
				limit: 50,
				sort: 'name'
			})
		);
		await ui.click(
			await waitFor(() => {
				const el = document.querySelector('[data-combobox-item]');
				if (!el) throw new Error('no option');
				return el;
			})
		);
		// The field holds the choice; the list may or may not be open again by now (it follows the text).
		await waitFor(() =>
			expect(screen.getByRole('combobox', { name: 'Позиция' })).toHaveValue(
				'Дисплей iPhone · Арт. 9'
			)
		);
		await ui.click(screen.getByRole('button', { name: 'Положить' }));
		await waitFor(() =>
			expect(onsubmit).toHaveBeenCalledWith(
				expect.objectContaining({ id: 9, version: 1 }),
				{ rack_id: 2, shelf: 2, cell: 4 },
				4,
				0
			)
		);
	});

	it('does not lay a position whose name was edited after it was chosen', async () => {
		const ui = userEvent.setup();
		api.listStock.mockResolvedValue({
			items: [stockItem({ id: 9, unplaced: 4 })],
			total: 1,
			place: null
		});
		const onsubmit = vi.fn().mockResolvedValue(undefined);
		render(Harness, { onsubmit, reload: vi.fn() });
		const field = screen.getByRole('combobox', { name: 'Позиция' });
		await ui.type(field, 'диспл');
		await ui.click(
			await waitFor(() => {
				const el = document.querySelector('[data-combobox-item]');
				if (!el) throw new Error('no option');
				return el;
			})
		);
		await ui.type(field, 'x');
		await ui.click(screen.getByRole('button', { name: 'Положить' }));
		expect(await screen.findByText('Выберите позицию из списка')).toBeInTheDocument();
		expect(onsubmit).not.toHaveBeenCalled();
	});
});
