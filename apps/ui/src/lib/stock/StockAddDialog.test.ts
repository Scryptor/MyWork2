import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { POINTS } from '#lib/app/fixtures.test-helper.js';

const api = vi.hoisted(() => ({
	createStockItem: vi.fn(),
	stockDeviceValues: vi.fn().mockResolvedValue([]),
	stockSummary: vi.fn(),
	listStockRacks: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
const dict = vi.hoisted(() => ({ listDictionary: vi.fn() }));
vi.mock('#lib/api/catalogs.js', () => dict);
const context = vi.hoisted(() => ({
	can: () => true,
	point: null as number | null,
	points: [] as typeof POINTS
}));
vi.mock('#lib/app/context.svelte.js', () => ({ app: context }));

import { rack } from './places.test-helper.js';
import { category } from './categories.test-helper.js';
import Harness from './StockAddDialogHarness.test-helper.svelte';

const validation = (field: string, code: string, message = 'x') =>
	new ApiError(422, 'validation', 'Неверно', {
		code: 'validation',
		message: 'Неверно',
		fields: [{ field, code, message }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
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
	context.point = null;
	context.points = [...POINTS, { ...POINTS[0]!, id: 3, name: 'Север' }];
	dict.listDictionary.mockResolvedValue([]);
	api.stockDeviceValues.mockResolvedValue([]);
	api.stockSummary.mockResolvedValue({ restock: 0 });
	api.listStockRacks.mockResolvedValue([]);
});

describe('StockAddDialog', () => {
	it('для остатка без ячейки берёт точку списка раньше точки компьютера', async () => {
		context.point = 1;
		const ui = userEvent.setup();
		api.createStockItem.mockResolvedValue({ id: 9 });
		render(Harness, { preferredPoint: 3 });
		expect(screen.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Север');
		await ui.type(screen.getByRole('textbox', { name: 'Количество' }), '7');
		await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
		expect(api.createStockItem).toHaveBeenCalledWith(
			expect.objectContaining({ service_point_id: 3, quantity: 7, place: null })
		);
	});

	it('автоматически выбирает единственную действующую точку и учитывает явное «без точки»', () => {
		context.points = [...POINTS];
		const { unmount } = render(Harness);
		expect(screen.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Центр');
		unmount();
		render(Harness, { preferredPoint: null });
		expect(screen.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Точка не указана');
	});

	it('выбор ячейки указывает её точку, ручная смена точки очищает ячейку', async () => {
		const ui = userEvent.setup();
		context.point = 1;
		api.listStockRacks.mockResolvedValue([{ ...rack(1, 'A', 1, 2), service_point_id: 3 }]);
		api.createStockItem.mockResolvedValue({ id: 9 });
		render(Harness);
		const point = screen.getByRole('combobox', { name: 'Точка' });
		expect(point).toHaveTextContent('Центр');
		const cell = await screen.findByRole('combobox', { name: 'Ячейка' });
		await ui.type(cell, 'A-1');
		await ui.click(await option());
		expect(point).toHaveTextContent('Север');
		point.focus();
		await ui.keyboard('{Enter}');
		await ui.click(await screen.findByText('Центр', { selector: '[role="option"]' }));
		expect(cell).toHaveValue('');
		await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
		expect(api.createStockItem).toHaveBeenCalledWith(
			expect.objectContaining({ service_point_id: 1, place: null })
		);
	});

	it('позволяет убрать ячейку, сохранив её точку', async () => {
		const ui = userEvent.setup();
		api.listStockRacks.mockResolvedValue([{ ...rack(1, 'A', 1, 2), service_point_id: 3 }]);
		api.createStockItem.mockResolvedValue({ id: 9 });
		render(Harness);
		await ui.type(screen.getByRole('textbox', { name: 'Количество' }), '4');
		const cell = await screen.findByRole('combobox', { name: 'Ячейка' });
		await ui.type(cell, 'A-1');
		await ui.click(await option());
		await ui.click(screen.getByRole('button', { name: 'Без ячейки' }));
		expect(cell).toHaveValue('');
		await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
		expect(api.createStockItem).toHaveBeenCalledWith(
			expect.objectContaining({ service_point_id: 3, quantity: 4, place: null })
		);
	});

	it('подставляет открытую категорию и сохраняет ввод при обновлении дерева', async () => {
		const ui = userEvent.setup();
		const categories = [category(8, null, 'Ноутбуки'), category(9, 8, 'Матрицы')];
		api.createStockItem.mockResolvedValue({ id: 5 });
		const { rerender } = render(Harness, { categories, categoryId: 9 });
		expect(screen.getByRole('button', { name: 'Категория' })).toHaveTextContent(
			/Ноутбуки.*Матрицы/
		);
		await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'M-1');
		await rerender({ categories: [...categories], categoryId: 8 });
		await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
		await waitFor(() =>
			expect(api.createStockItem).toHaveBeenCalledWith(
				expect.objectContaining({ category_id: 9, model: 'M-1', place: null })
			)
		);
	});

	it('a refusal of the server stays at its field and what was typed is kept', async () => {
		const ui = userEvent.setup();
		api.createStockItem.mockRejectedValue(validation('price', 'out_of_range'));
		render(Harness);
		await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'M-1');
		await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
		expect(await screen.findByText('Цена — от 0 до 10 000 000 ₽')).toBeInTheDocument();
		expect(screen.getByRole('textbox', { name: 'Модель' })).toHaveValue('M-1');
		expect(screen.getByRole('dialog', { name: 'Новая позиция' })).toBeInTheDocument();
	});

	// A base imported before the stock module: its first position closes the transfer of the stock of MyWork 2
	// (decision 17), so the dialog says it before that position is made.
	it('warns while the stock of MyWork 2 waits to be transferred', async () => {
		const { unmount } = render(Harness, { legacyPending: true });
		expect(
			screen.getByText(
				'Склад MyWork 2 ещё не перенесён: после этой позиции перенести его будет нельзя.'
			)
		).toBeInTheDocument();
		unmount();
		render(Harness);
		expect(screen.getByRole('dialog', { name: 'Новая позиция' })).toBeInTheDocument();
		expect(screen.queryByText(/Склад MyWork 2 ещё не перенесён/)).not.toBeInTheDocument();
	});

	it('a double submit makes one position', async () => {
		const ui = userEvent.setup();
		let answer!: (v: unknown) => void;
		api.createStockItem.mockReturnValue(new Promise((r) => (answer = r)));
		render(Harness);
		await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'M-1');
		const add = screen.getByRole('button', { name: /^Добавить$/ });
		await ui.click(add);
		await ui.click(add);
		answer({ id: 5 });
		await waitFor(() => expect(screen.getByTestId('created')).toHaveTextContent('5'));
		expect(api.createStockItem).toHaveBeenCalledTimes(1);
	});

	describe('the cell', () => {
		it.each([null, 3])(
			'передаёт точку шкафа вместе с ячейкой для проверки привязки (%s)',
			async (point) => {
				const ui = userEvent.setup();
				context.point = 1;
				api.listStockRacks.mockResolvedValue([
					rack(1, 'A', 1, 2),
					{ ...rack(2, 'B', 2, 4), service_point_id: point }
				]);
				api.createStockItem.mockResolvedValue({ id: 5 });
				render(Harness);
				await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'M-1');
				await ui.type(screen.getByRole('textbox', { name: 'Количество' }), '3');
				await ui.type(await screen.findByRole('combobox', { name: 'Ячейка' }), 'B-2-4');
				await ui.click(await option());
				await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
				await waitFor(() => expect(api.createStockItem).toHaveBeenCalled());
				expect(api.createStockItem.mock.calls[0]![0].service_point_id).toBe(point ?? 0);
				expect(api.createStockItem.mock.calls[0]![0].place).toEqual({
					rack_id: 2,
					shelf: 2,
					cell: 4
				});
			}
		);

		it('has no field and no cell without racks', async () => {
			const ui = userEvent.setup();
			api.createStockItem.mockResolvedValue({ id: 5 });
			render(Harness);
			await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'M-1');
			await waitFor(() => expect(api.listStockRacks).toHaveBeenCalled());
			expect(screen.queryByRole('combobox', { name: 'Ячейка' })).not.toBeInTheDocument();
			await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
			await waitFor(() => expect(api.createStockItem).toHaveBeenCalled());
			expect(api.createStockItem.mock.calls[0]![0].place).toBeNull();
			expect(api.createStockItem.mock.calls[0]![0].category_id).toBeNull();
		});

		it('tells no_such_place under the field', async () => {
			const ui = userEvent.setup();
			api.listStockRacks.mockResolvedValue([rack(1, 'A', 1, 2)]);
			api.createStockItem.mockRejectedValue(
				validation('place', 'no_such_place', 'Такого места на складе нет')
			);
			render(Harness);
			await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'M-1');
			await ui.type(await screen.findByRole('combobox', { name: 'Ячейка' }), 'A-1');
			await ui.click(await option());
			await ui.click(screen.getByRole('button', { name: /^Добавить$/ }));
			expect(await screen.findByText('Такого места на складе нет')).toBeInTheDocument();
		});
	});
});

it('при создании учитывает введённые модели без отдельного подтверждения, не теряет их после ошибки', async () => {
	const ui = userEvent.setup();
	api.createStockItem
		.mockRejectedValueOnce(validation('price', 'out_of_range'))
		.mockResolvedValue({ id: 9 });
	api.stockDeviceValues.mockImplementation(async ({ brand }) => (brand ? [] : ['Кит']));
	render(Harness);
	await ui.click(screen.getByRole('button', { name: 'Добавить бренд' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимый бренд' }), 'Ки');
	await ui.click(await screen.findByText('Кит'));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'A1, A2');
	await ui.click(screen.getByRole('button', { name: 'Добавить' }));
	await screen.findByText(/Цена — от/);
	expect(screen.getByText('A1')).toBeVisible();
	await ui.click(screen.getByRole('button', { name: 'Добавить' }));
	expect(api.createStockItem).toHaveBeenCalledTimes(2);
	for (const [data] of api.createStockItem.mock.calls)
		expect(data.compatibility).toEqual([
			{ brand: 'Кит', model: 'A1' },
			{ brand: 'Кит', model: 'A2' }
		]);
});

it.each(['compatibility', 'service_point_id'])(
	'при отказе на неизвестное поле %s сохраняет ввод и не повторяет создание без пары',
	async (field) => {
		const ui = userEvent.setup();
		const message = `Некорректный запрос: unknown field \`${field}\``;
		api.createStockItem.mockRejectedValueOnce(new ApiError(400, 'bad_request', message, null));
		render(Harness);
		await ui.click(screen.getByRole('button', { name: 'Добавить бренд' }));
		await ui.type(screen.getByRole('combobox', { name: 'Совместимый бренд' }), 'Кит');
		await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'М1');
		await ui.click(screen.getByRole('button', { name: 'Добавить' }));
		expect(screen.getByRole('button', { name: 'Убрать Кит М1' })).toBeVisible();
		expect(api.createStockItem).toHaveBeenCalledTimes(1);
		if (field === 'compatibility')
			expect(screen.getByRole('alert')).toHaveTextContent(/обновите сервер/i);
		else expect(screen.queryByText(/обновите сервер/i)).toBeNull();
	}
);

it('не теряет новую пару, если перед её вводом дополнительная модель стала основной', async () => {
	const ui = userEvent.setup();
	api.createStockItem.mockResolvedValue({ id: 9 });
	render(Harness);
	await ui.type(screen.getByRole('combobox', { name: 'Бренд' }), 'Кит');
	await ui.click(screen.getByRole('button', { name: 'Добавить модель для Кит' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'A1');
	await ui.click(screen.getByRole('button', { name: 'Добавить модели' }));
	await ui.type(screen.getByRole('textbox', { name: 'Модель' }), 'A1');
	await ui.click(screen.getByRole('button', { name: 'Добавить модель для Кит' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'A2');
	await ui.click(screen.getByRole('button', { name: 'Добавить' }));
	expect(api.createStockItem).toHaveBeenCalledWith(
		expect.objectContaining({ model: 'A1', compatibility: [{ brand: 'Кит', model: 'A2' }] })
	);
});

it('Enter после ввода нескольких моделей добавляет их в список и оставляет форму открытой', async () => {
	const ui = userEvent.setup();
	render(Harness);
	await ui.click(screen.getByRole('button', { name: 'Добавить бренд' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимый бренд' }), 'Лира');
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'M3, M4{Enter}');
	expect(screen.getByText('M4')).toBeVisible();
	expect(api.createStockItem).not.toHaveBeenCalled();
});
