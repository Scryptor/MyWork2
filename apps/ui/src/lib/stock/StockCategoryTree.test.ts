import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { category, data } from './categories.test-helper.js';
import StockCategoryTree from './StockCategoryTreeHarness.test-helper.svelte';
import StockCategoryPicker from './StockCategoryPicker.svelte';

const api = vi.hoisted(() => ({
	createStockCategory: vi.fn(),
	updateStockCategory: vi.fn(),
	deleteStockCategory: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
beforeEach(() => vi.clearAllMocks());
const props = () => ({
	data,
	selected: 2,
	canEdit: true,
	compact: false,
	onselect: vi.fn(),
	oncollapse: vi.fn(),
	onchange: vi.fn(),
	ondistribute: vi.fn()
});
const button = (name: string) => screen.getByRole('button', { name });
const openMenu = async (name: string) => {
	button('Действия с категорией ' + name).focus();
	await userEvent.keyboard('{Enter}');
	return within(await screen.findByRole('menu', { hidden: true }));
};
describe('Панель категорий склада', () => {
	it('показывает число позиций, различает выбор и сворачивание, «Все» и «Без категории»', async () => {
		const ui = userEvent.setup();
		const p = props();
		render(StockCategoryTree, p);
		expect(button('Все позиции')).toHaveTextContent('7');
		expect(button('Матрицы')).toHaveAttribute('aria-pressed', 'true');
		expect(button('BOE')).toHaveTextContent('2');
		await ui.click(button('Свернуть Матрицы'));
		expect(screen.queryByRole('button', { name: 'BOE' })).toBeNull();
		expect(p.onselect).not.toHaveBeenCalled();
		await ui.click(button('Развернуть Матрицы'));
		await ui.click(button('BOE'));
		await ui.click(button('Без категории'));
		await ui.click(button('Все позиции'));
		expect(p.onselect.mock.calls).toEqual([[4], [0], [null]]);
		await ui.click(button('Распределить позиции'));
		expect(p.ondistribute).toHaveBeenCalledOnce();
	});
	it('при обновлении остатков сохраняет раскрытую пользователем ветку', async () => {
		const ui = userEvent.setup();
		const p = props();
		const { rerender } = render(StockCategoryTree, p);
		await ui.click(button('Развернуть Планшеты'));
		await rerender({
			...p,
			data: { ...data, categories: data.categories.map((c) => ({ ...c, positions: 5 })) }
		});
		expect(screen.getAllByRole('button', { name: 'Матрицы' })).toHaveLength(2);
	});
	it('скрывает редактирование у читателя, ищет по пути и закрывает узкую панель при выборе', async () => {
		const ui = userEvent.setup();
		const p = props();
		render(StockCategoryTree, { ...p, compact: true, canEdit: false, selected: null });
		expect(screen.queryByRole('button', { name: 'Создать категорию' })).toBeNull();
		expect(screen.queryByRole('button', { name: /Действия с категорией/ })).toBeNull();
		expect(screen.queryByRole('button', { name: 'Распределить позиции' })).toBeNull();
		await ui.click(button('Найти категорию'));
		await ui.type(screen.getByRole('searchbox', { name: 'Найти категорию' }), 'boe');
		await ui.click(button('BOE'));
		expect(p.onselect).toHaveBeenCalledWith(4);
		expect(p.oncollapse).toHaveBeenCalledOnce();
	});
	it('создаёт подкатегорию в выбранной ветке и ждёт её появления в общем списке', async () => {
		const ui = userEvent.setup();
		const p = props();
		const { rerender } = render(StockCategoryTree, p);
		const created = category(8, 2, 'LG');
		api.createStockCategory.mockResolvedValue(created);
		const menu = await openMenu('Матрицы');
		await ui.click(menu.getByText('Добавить подкатегорию'));
		await ui.type(await screen.findByRole('textbox', { name: 'Название' }), ' LG ');
		await ui.click(button('Создать'));
		expect(api.createStockCategory).toHaveBeenCalledWith({ name: 'LG', parent_id: 2 });
		expect(p.onchange).toHaveBeenCalledOnce();
		expect(p.onselect).not.toHaveBeenCalled();
		await rerender({ ...p, data: { ...data, categories: [...data.categories, created] } });
		await waitFor(() => expect(p.onselect).toHaveBeenCalledWith(8));
	});
	it('переименовывает только изменённое поле и сохраняет форму при конфликте', async () => {
		const ui = userEvent.setup();
		const p = props();
		render(StockCategoryTree, p);
		api.updateStockCategory.mockRejectedValue(
			new ApiError(409, 'conflict', 'Категория уже изменена', null)
		);
		const menu = await openMenu('Матрицы');
		await ui.click(menu.getByText('Переименовать'));
		const name = await screen.findByRole('textbox', { name: 'Название' });
		await ui.clear(name);
		await ui.type(name, 'Экраны');
		await ui.click(button('Сохранить'));
		expect(api.updateStockCategory).toHaveBeenCalledWith(2, 3, { name: 'Экраны' });
		expect(await screen.findByRole('alert')).toHaveTextContent('Категория уже изменена');
		expect(name).toHaveValue('Экраны');
	});
	it('исключает переносимую ветку и передаёт явный null для верхнего уровня', async () => {
		const ui = userEvent.setup();
		const p = props();
		render(StockCategoryTree, p);
		api.updateStockCategory.mockResolvedValue(category(2, null, 'Матрицы', 2));
		const menu = await openMenu('Матрицы');
		await ui.click(menu.getByText('Переместить'));
		await ui.click(await screen.findByRole('button', { name: 'Родительская категория' }));
		const choice = within(
			(await screen.findByPlaceholderText('Найти категорию')).closest(
				'[role=dialog]'
			) as HTMLElement
		);
		expect(choice.queryByText('Матрицы')).toBeNull();
		expect(choice.queryByText('BOE')).toBeNull();
		await ui.click(choice.getByText('Верхний уровень'));
		await ui.click(button('Сохранить'));
		expect(api.updateStockCategory).toHaveBeenCalledWith(2, 3, { parent_id: null });
		expect(p.onchange).toHaveBeenCalledOnce();
	});
	it('отказывается удалять занятую категорию', async () => {
		const ui = userEvent.setup();
		render(StockCategoryTree, props());
		const menu = await openMenu('Матрицы');
		await ui.click(menu.getByText('Удалить'));
		expect(screen.queryByRole('alertdialog')).toBeNull();
		expect(api.deleteStockCategory).not.toHaveBeenCalled();
	});
	it('удаляет пустую категорию только после подтверждения с исходной версией', async () => {
		const ui = userEvent.setup();
		const p = props();
		render(StockCategoryTree, { ...p, selected: 7 });
		const menu = await openMenu('Разъёмы');
		await ui.click(menu.getByText('Удалить'));
		const confirm = await screen.findByRole('alertdialog');
		expect(api.deleteStockCategory).not.toHaveBeenCalled();
		await ui.click(within(confirm).getByRole('button', { name: 'Удалить' }));
		expect(api.deleteStockCategory).toHaveBeenCalledWith(7, 3);
		expect(p.onselect).toHaveBeenCalledWith(null);
		expect(p.onchange).toHaveBeenCalledOnce();
	});
});
describe('Поле категории', () => {
	it('при распределении позволяет вернуться к подбору по полям карточки', async () => {
		const ui = userEvent.setup();
		const onchange = vi.fn();
		render(StockCategoryPicker, {
			categories: data.categories,
			value: 4,
			suggested: true,
			onchange
		});
		await ui.click(button('Категория'));
		const pop = within(await screen.findByRole('dialog', { hidden: true }));
		await ui.click(pop.getByText('По полям карточки'));
		expect(onchange).toHaveBeenCalledWith(null);
		expect(button('Категория')).toHaveTextContent('По полям карточки');
	});
	it('показывает путь и позволяет снять или изменить выбор', async () => {
		const ui = userEvent.setup(),
			onchange = vi.fn();
		render(StockCategoryPicker, { categories: data.categories, value: 4, onchange });
		expect(button('Категория')).toHaveTextContent('Ноутбуки › Матрицы › BOE');
		await ui.click(button('Категория'));
		const pop = within(await screen.findByRole('dialog', { hidden: true }));
		await ui.click(pop.getByText('Без категории'));
		expect(onchange).toHaveBeenCalledWith(null);
		await ui.click(button('Категория'));
		const choice = within(await screen.findByRole('dialog', { hidden: true }));
		await ui.type(choice.getByPlaceholderText('Найти категорию'), 'BOE');
		await ui.click(choice.getByText('BOE'));
		expect(onchange).toHaveBeenLastCalledWith(4);
	});
	it('запрещает редактирование без права', () => {
		render(StockCategoryPicker, { categories: data.categories, value: 4, readonly: true });
		expect(button('Категория')).toBeDisabled();
	});
});
