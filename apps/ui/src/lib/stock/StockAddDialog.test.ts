import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { NewStockItem } from '$api/NewStockItem';
import { ApiError } from '#lib/api/client.js';
import { POINTS } from '#lib/app/fixtures.test-helper.js';

const api = vi.hoisted(() => ({
	createStockItem: vi.fn(),
	createStockEntry: vi.fn(),
	listStockOffers: vi.fn().mockResolvedValue({ items: [], total: 0 }),
	stockDeviceValues: vi.fn().mockResolvedValue([]),
	stockSummary: vi.fn(),
	listStockRacks: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/stock-catalog.js', () => api);
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
const dict = vi.hoisted(() => ({ listDictionary: vi.fn() }));
vi.mock('#lib/api/catalogs.js', () => dict);
const context = vi.hoisted(() => ({
	stockCatalogSupported: false,
	stockEntryPurchaseSupported: false,
	can: () => true,
	point: null as number | null,
	get activePoints() {
		return this.points.filter((p) => !p.archived);
	},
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
	context.stockCatalogSupported = false;
	context.stockEntryPurchaseSupported = false;
	context.point = null;
	context.points = [...POINTS, { ...POINTS[0]!, id: 3, name: 'Север' }];
	dict.listDictionary.mockResolvedValue([]);
	api.stockDeviceValues.mockResolvedValue([]);
	api.stockSummary.mockResolvedValue({ restock: 0 });
	api.listStockRacks.mockResolvedValue([]);
});

describe('StockAddDialog', () => {
	it('повтор загрузки шкафов не сбрасывает модель', async () => {
		api.listStockRacks
			.mockRejectedValueOnce(new Error())
			.mockResolvedValueOnce([rack(1, 'A', 1, 2)]);
		render(Harness);
		await userEvent.type(screen.getByRole('textbox', { name: 'Модель' }), 'Модель 3');
		expect(await screen.findByText('Не удалось загрузить шкафы')).toBeVisible();
		await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		expect(await screen.findByRole('combobox', { name: 'Ячейка' })).toBeVisible();
		expect(screen.getByRole('textbox', { name: 'Модель' })).toHaveValue('Модель 3');
	});

	it('при выборе ячейки предупреждает о нулевом количестве до ввода остатка', async () => {
		api.listStockRacks.mockResolvedValue([rack(1, 'A', 1, 2)]);
		render(Harness);
		const ui = userEvent.setup();
		await ui.type(await screen.findByRole('combobox', { name: 'Ячейка' }), 'A-1');
		await ui.click(await option());
		const hint = 'При нулевом количестве ячейка не сохранится';
		expect(screen.getByText(hint)).toBeVisible();
		await ui.type(screen.getByRole('textbox', { name: 'Количество' }), '3');
		expect(screen.queryByText(hint)).toBeNull();
	});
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

const button = (name: string) => screen.getByRole('button', { name });
const nameField = () =>
	screen.getByRole(context.stockCatalogSupported ? 'combobox' : 'textbox', {
		name: 'Наименование'
	}) as HTMLInputElement;
const quantity = () => screen.getByRole('textbox', { name: 'Количество' });
const againLabel = 'Сохранить и создать ещё';
function sample(over: Partial<NewStockItem> = {}): NewStockItem {
	return {
		name: '',
		category_id: 8,
		part_type: 'Дисплей',
		device_type: '',
		brand: 'Кит',
		model: 'М1',
		color: 'Чёрный',
		note: 'С рамкой',
		price: 220000,
		quantity: 0,
		restock_threshold: 2,
		compatibility: [{ brand: 'Кит', model: 'М2' }],
		place: null,
		...over
	};
}

describe('Копия и серия', () => {
	beforeEach(() => {
		context.stockCatalogSupported = true;
		api.createStockEntry.mockResolvedValue({ id: 419 });
	});

	it('Составное имя меняется вместе с цветом', async () => {
		const ui = userEvent.setup();
		const seed = sample();
		render(Harness, {
			seed,
			sourceId: 416,
			categories: [category(8, null, 'Экраны')],
			preferredPoint: 3
		});
		expect(screen.getByRole('dialog', { name: /Копия позиции/ })).toHaveTextContent(/арт\. 416/i);
		expect(screen.getByText(/Количество сброшено до нуля/)).toBeVisible();
		expect(nameField()).toHaveValue('');
		expect(nameField()).toHaveAttribute('placeholder', 'Дисплей Кит М1 Чёрный');
		expect(button('Категория')).toHaveTextContent('Экраны');
		expect(screen.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Север');
		expect(quantity()).toHaveValue('0');
		const color = screen.getByRole('combobox', { name: 'Цвет' });
		await ui.clear(color);
		await ui.type(color, 'Белый');
		expect(nameField()).toHaveAttribute('placeholder', 'Дисплей Кит М1 Белый');
		await ui.click(button('Добавить'));
		expect(api.createStockEntry).toHaveBeenCalledWith({
			item: sample({ color: 'Белый', service_point_id: 3 }),
			request_key: expect.any(String)
		});
		expect(api.createStockItem).not.toHaveBeenCalled();
		expect(seed.color).toBe('Чёрный');
	});

	it('предупреждает только ниже порога, позволяет обнулить и сохранить новый порог отдельно от образца', async () => {
		const ui = userEvent.setup();
		const seed = sample();
		render(Harness, { seed, sourceId: 416 });
		expect(screen.getByText(/попадёт в «Докупить» при остатке 0/i)).toBeVisible();
		await ui.type(quantity(), '2');
		expect(screen.queryByText('Обнулить порог')).toBeNull();
		await ui.clear(quantity());
		await ui.type(quantity(), '1');
		await ui.click(button('Обнулить порог'));
		expect(screen.queryByText('Обнулить порог')).toBeNull();
		expect(screen.getByRole('textbox', { name: 'Докупить при' })).toHaveValue('0');
		await ui.click(button('Добавить'));
		expect(api.createStockEntry.mock.calls[0]![0].item).toMatchObject({
			quantity: 1,
			restock_threshold: 0
		});
		expect(seed.restock_threshold).toBe(2);
	});

	it('при полном совпадении даже с иным количеством ждёт отдельного подтверждения и допускает отмену', async () => {
		const ui = userEvent.setup();
		render(Harness, { seed: sample({ name: 'Мой модуль', restock_threshold: 0 }), sourceId: 416 });
		expect(screen.queryByText('Обнулить порог')).toBeNull();
		await ui.type(nameField(), ' ');
		await ui.type(quantity(), '4');
		await ui.click(button(againLabel));
		const question = within(await screen.findByRole('alertdialog'));
		expect(question.getByText(/описание.*совпадает/i)).toBeVisible();
		await ui.keyboard('{Control>}{Enter}{/Control}');
		await ui.click(question.getByRole('button', { name: 'Отмена' }));
		expect(api.createStockEntry).not.toHaveBeenCalled();
		expect(quantity()).toHaveValue('4');
		await ui.click(button(againLabel));
		await ui.click(
			within(await screen.findByRole('alertdialog')).getByRole('button', {
				name: 'Создать отдельно'
			})
		);
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
		expect(await screen.findByText('Добавлена позиция · арт. 419')).toBeVisible();
		expect(quantity()).toHaveValue('0');
		expect(nameField()).toHaveValue('Мой модуль');
		expect(screen.getByTestId('created')).toHaveAttribute('data-series', 'true');
		await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
		await ui.click(button('Отмена'));
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
	});

	it('оставляет старый текст целиком, показывает оба ограничения и фокусирует первое неверное поле', async () => {
		const ui = userEvent.setup();
		const name = 'М'.repeat(201);
		const note = 'Я'.repeat(2001);
		render(Harness, { seed: sample({ name, note }), sourceId: 416 });
		expect(nameField()).toHaveValue(name);
		const remark = screen.getByRole('textbox', { name: 'Примечание' });
		expect(remark).toHaveValue(note);
		await ui.click(button('Добавить'));
		expect(nameField()).toHaveFocus();
		expect(screen.getByText('Наименование — не длиннее 200 знаков')).toBeVisible();
		expect(screen.getByText('Примечание — не длиннее 2000 знаков')).toBeVisible();
		expect(api.createStockEntry).not.toHaveBeenCalled();
		await fireEvent.input(nameField(), { target: { value: 'М'.repeat(199) + '📱' } });
		await fireEvent.input(remark, { target: { value: 'Исправлено' } });
		await ui.click(button('Добавить'));
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
		expect(api.createStockEntry.mock.calls[0]![0].item.name).toBe('М'.repeat(199) + '📱');
	});

	it('серия из обычной формы берёт последнюю сохранённую, очищает количество, ячейку и ошибки, сохраняет точку', async () => {
		const ui = userEvent.setup();
		api.listStockRacks.mockResolvedValue([{ ...rack(1, 'A', 1, 2), service_point_id: 3 }]);
		api.createStockEntry
			.mockRejectedValueOnce(validation('price', 'out_of_range'))
			.mockResolvedValueOnce({ id: 420 })
			.mockResolvedValueOnce({ id: 421 });
		render(Harness, { preferredPoint: 1 });
		await ui.type(nameField(), ' Экран ');
		await ui.type(quantity(), '5');
		await ui.type(await screen.findByRole('combobox', { name: 'Ячейка' }), 'A-1');
		await ui.click(await option());
		await ui.click(button(againLabel));
		expect(await screen.findByText(/Цена — от/)).toBeVisible();
		expect(screen.getByRole('textbox', { name: 'Цена' })).toHaveFocus();
		const body = screen.getByRole('dialog').querySelector<HTMLElement>('.mw-dialog-body')!;
		body.scrollTop = 380;
		await ui.click(button(againLabel));
		expect(await screen.findByText('Добавлена позиция · арт. 420')).toBeVisible();
		expect(body.scrollTop).toBe(0);
		expect(screen.queryByText(/Цена — от/)).toBeNull();
		expect(quantity()).toHaveValue('0');
		expect(screen.getByRole('combobox', { name: 'Ячейка' })).toHaveValue('');
		expect(screen.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Север');
		expect(nameField()).toHaveValue('Экран');
		expect(nameField()).toHaveFocus();
		expect(nameField().selectionStart).toBe(0);
		expect(nameField().selectionEnd).toBe(5);
		await ui.keyboard('Модуль{Control>}{Enter}{/Control}');
		await waitFor(() => expect(screen.getByTestId('created')).toHaveTextContent('421'));
		expect(screen.getByTestId('created')).toHaveAttribute('data-series', 'false');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		const first = api.createStockEntry.mock.calls[1]![0];
		const second = api.createStockEntry.mock.calls[2]![0];
		expect(first.item).toMatchObject({
			name: 'Экран',
			quantity: 5,
			place: { rack_id: 1, shelf: 1, cell: 1 },
			service_point_id: 3
		});
		expect(second.item).toMatchObject({
			name: 'Модуль',
			quantity: 0,
			place: null,
			service_point_id: 3
		});
		expect(second.request_key).not.toBe(first.request_key);
	});

	it('два быстрых нажатия и Ctrl+Enter не дублируют запись, после потери ответа доступен только явный повтор', async () => {
		const ui = userEvent.setup();
		let interrupt!: (error: Error) => void;
		api.createStockEntry.mockReturnValueOnce(new Promise((_, reject) => (interrupt = reject)));
		render(Harness);
		await ui.type(nameField(), 'Шлейф');
		const more = button(againLabel);
		await ui.dblClick(more);
		await ui.keyboard('{Control>}{Enter}{/Control}{Escape}');
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
		expect(nameField()).toBeDisabled();
		interrupt(new Error('Связь прервалась'));
		expect(await screen.findByText(/Ответ сервера не получен/)).toBeVisible();
		expect(nameField()).toBeDisabled();
		expect(screen.queryByRole('button', { name: againLabel })).toBeNull();
		await ui.keyboard('{Control>}{Enter}{/Control}{Escape}');
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
		await ui.click(button('Повторить'));
		expect(await screen.findByText('Добавлена позиция · арт. 419')).toBeVisible();
		expect(nameField()).toBeEnabled();
		expect(api.createStockEntry.mock.calls[1]![0]).toEqual(api.createStockEntry.mock.calls[0]![0]);
	});

	it('закрытие после обрыва оставляет сверку по журналу без повторного запроса', async () => {
		const ui = userEvent.setup();
		const oncheck = vi.fn();
		api.createStockEntry.mockRejectedValueOnce(new Error('Связь прервалась'));
		render(Harness, { oncheck });
		await ui.type(nameField(), 'Крышка');
		await ui.click(button('Добавить'));
		expect(await screen.findByText(/сверьте.*журнал/i)).toBeVisible();
		await ui.click(button('Закрыть форму'));
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(oncheck).toHaveBeenCalledOnce();
		expect(api.createStockEntry).toHaveBeenCalledOnce();
	});

	it('при закрытии несохранённого варианта можно вернуться к вводу или отказаться от него', async () => {
		const ui = userEvent.setup();
		render(Harness, { seed: sample(), sourceId: 416 });
		await ui.type(nameField(), 'Мой модуль');
		await ui.keyboard('{Escape}');
		const confirm = within(await screen.findByRole('alertdialog'));
		await ui.click(confirm.getByRole('button', { name: 'Отмена' }));
		expect(nameField()).toHaveValue('Мой модуль');
		await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
		await ui.click(button('Отмена'));
		await ui.click(
			within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Не сохранять' })
		);
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.createStockEntry).not.toHaveBeenCalled();
	});
});

it('отложенный перенос требует согласия для конкретного импорта, новое предупреждение сбрасывает только его', async () => {
	const ui = userEvent.setup();
	context.stockCatalogSupported = true;
	api.createStockEntry
		.mockRejectedValueOnce(validation('price', 'out_of_range'))
		.mockRejectedValueOnce(validation('acknowledged_import_id', 'required'))
		.mockResolvedValueOnce({ id: 417 });
	const onrefreshlegacy = vi.fn(async () => {
		await rerender({ pendingImportId: 72 });
	});
	const { rerender } = render(Harness, {
		legacyPending: true,
		pendingImportId: 71,
		onrefreshlegacy
	});
	await ui.type(nameField(), 'Фотоаппарат');
	const agreement = () => screen.getByRole('checkbox', { name: /перенос/i });
	expect(
		screen.getByText(/После добавления позиций перенести старый склад отдельно уже нельзя/)
	).toBeVisible();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(api.createStockEntry).not.toHaveBeenCalled();
	await ui.click(agreement());
	await ui.click(button('Добавить'));
	expect(await screen.findByText(/Цена — от/)).toBeVisible();
	expect(agreement()).toBeChecked();
	expect(onrefreshlegacy).not.toHaveBeenCalled();
	await ui.click(button('Добавить'));
	await waitFor(() => expect(onrefreshlegacy).toHaveBeenCalledOnce());
	expect(agreement()).not.toBeChecked();
	expect(nameField()).toHaveValue('Фотоаппарат');
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(api.createStockEntry).toHaveBeenCalledTimes(2);
	await ui.click(agreement());
	await ui.click(button('Добавить'));
	expect(api.createStockEntry.mock.calls.map(([cmd]) => cmd.acknowledged_import_id)).toEqual([
		71, 71, 72
	]);
	expect(screen.getByTestId('created')).toHaveTextContent('417');
});

it('старый сервер оставляет ручное добавление, не получает новых полей или повтора после обрыва', async () => {
	const ui = userEvent.setup();
	api.createStockItem.mockRejectedValueOnce(new Error('Нет связи'));
	render(Harness, { legacyPending: true, pendingImportId: 7 });
	expect(screen.queryByRole('checkbox')).toBeNull();
	expect(screen.queryByRole('button', { name: againLabel })).toBeNull();
	await ui.type(nameField(), 'Рамка');
	await ui.click(button('Добавить'));
	expect(api.createStockItem).toHaveBeenCalledOnce();
	expect(api.createStockItem.mock.calls[0]![0]).toEqual({
		name: 'Рамка',
		category_id: null,
		part_type: '',
		device_type: '',
		brand: '',
		model: '',
		compatibility: [],
		color: '',
		note: '',
		price: 0,
		quantity: 0,
		restock_threshold: 0,
		place: null
	});
	expect(api.createStockEntry).not.toHaveBeenCalled();
	expect(screen.queryByRole('button', { name: 'Повторить' })).toBeNull();
	expect(nameField()).toHaveValue('Рамка');
});

it('при неверном количестве сочетание не отправляет прежнее значение', async () => {
	const ui = userEvent.setup();
	context.stockCatalogSupported = true;
	render(Harness);
	await ui.type(nameField(), 'Экран');
	await ui.type(quantity(), '4');
	await ui.clear(quantity());
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(quantity()).toHaveAttribute('aria-invalid', 'true');
	expect(api.createStockEntry).not.toHaveBeenCalled();
});

it('после записи следующая позиция использует новое имя и артикул образца, согласие на старый перенос больше не требуется', async () => {
	const ui = userEvent.setup();
	context.stockCatalogSupported = true;
	api.createStockEntry.mockResolvedValueOnce({ id: 741 });
	render(Harness, { legacyPending: true, pendingImportId: 47, preferredPoint: 3 });
	await ui.type(nameField(), 'Сканер');
	await ui.click(screen.getByRole('checkbox', { name: /перенос/i }));
	await ui.click(button(againLabel));
	expect(await screen.findByText('Добавлена позиция · арт. 741')).toBeVisible();
	expect(screen.queryByRole('checkbox')).toBeNull();
	await ui.click(button('Добавить'));
	expect(await screen.findByRole('alertdialog')).toHaveTextContent(/описание.*арт\. 741/i);
	expect(api.createStockEntry).toHaveBeenCalledOnce();
});

it.each(['Добавить', againLabel, 'Повторить'])(
	'во время записи кнопка «%s» сохраняет доступное имя и блокирует повтор',
	async (label) => {
		const ui = userEvent.setup();
		context.stockCatalogSupported = true;
		let finish!: (v: { id: number }) => void;
		if (label === 'Повторить') api.createStockEntry.mockRejectedValueOnce(new Error('Обрыв связи'));
		api.createStockEntry.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
		render(Harness);
		await ui.type(nameField(), 'Наклейка');
		if (label === 'Повторить') await ui.click(button('Добавить'));
		const action = button(label);
		await ui.click(action);
		expect(action).toBeDisabled();
		expect(action).toHaveAttribute('aria-busy', 'true');
		expect(action).toHaveAccessibleName(label);
		finish({ id: 18 });
		await waitFor(() => expect(screen.getByTestId('created')).toHaveTextContent('18'));
	}
);

describe('Оплата первой партии', () => {
	beforeEach(() => {
		context.stockCatalogSupported = true;
		context.stockEntryPurchaseSupported = true;
		api.createStockEntry.mockResolvedValue({ id: 419 });
	});
	const pay = () => screen.getByRole('checkbox', { name: /^Учесть закупку в кассе/ });
	const paid = () => screen.getByRole('textbox', { name: /Оплачено/ });
	it('считает сумму, сохраняет исправление и сбрасывает оплату для следующей позиции', async () => {
		const ui = userEvent.setup();
		render(Harness, { preferredPoint: 3 });
		expect(pay()).not.toBeChecked();
		await fireEvent.input(quantity(), { target: { value: '2' } });
		await fireEvent.input(screen.getByRole('textbox', { name: 'Цена' }), {
			target: { value: '150,01' }
		});
		await ui.click(pay());
		expect(paid()).toHaveValue('300,02');
		await fireEvent.input(paid(), { target: { value: '285' } });
		expect(screen.getByText(/Себестоимость в заказе/)).toBeVisible();
		await ui.click(screen.getByRole('radio', { name: 'Карта' }));
		await ui.type(screen.getByRole('textbox', { name: 'Примечание к закупке' }), 'Партия');
		await ui.clear(quantity());
		await ui.type(quantity(), '3');
		await ui.click(button(againLabel));
		expect(api.createStockEntry).toHaveBeenCalledWith(
			expect.objectContaining({
				item: expect.objectContaining({ service_point_id: 3, quantity: 3, price: 15001, note: '' }),
				purchase: { payment: { amount: 28500, method: 'card' }, note: 'Партия' }
			})
		);
		expect(await screen.findByText('Добавлена позиция · арт. 419')).toBeVisible();
		expect(pay()).not.toBeChecked();
		expect(screen.queryByRole('textbox', { name: /Оплачено/ })).toBeNull();
	});
	it('при нулевой оплате блокирует горячую клавишу и позволяет внести остаток без платежа', async () => {
		const ui = userEvent.setup();
		render(Harness);
		await ui.type(quantity(), '2');
		await ui.click(pay());
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(api.createStockEntry).not.toHaveBeenCalled();
		await ui.click(pay());
		await ui.click(button('Добавить'));
		expect(api.createStockEntry.mock.calls[0]![0]).not.toHaveProperty('purchase');
	});
	it('на старом сервере не предлагает оплату', () => {
		context.stockEntryPurchaseSupported = false;
		render(Harness);
		expect(screen.queryByRole('checkbox', { name: /^Учесть закупку в кассе/ })).toBeNull();
	});
});
