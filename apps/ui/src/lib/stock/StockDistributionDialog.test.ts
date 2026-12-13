import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { data } from './categories.test-helper.js';
import StockDistributionDialog from './StockDistributionDialog.svelte';
const api = vi.hoisted(() => ({ stockDistribution: vi.fn(), distributeStock: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);

beforeEach(() => {
	vi.clearAllMocks();
	api.stockDistribution.mockResolvedValue({
		token: 'seen',
		uncategorized: 4,
		groups: [
			{
				id: 12,
				device_type: 'Ноутбуки',
				part_type: 'Матрицы',
				category_id: 2,
				items: [{ id: 12, display_name: 'Матрица BOE', version: 1 }]
			},
			{
				id: 45,
				device_type: 'Смартфон',
				part_type: 'Модуль',
				category_id: null,
				items: [
					{ id: 45, display_name: 'Экран', version: 3 },
					{ id: 46, display_name: 'Экран с рамкой', version: 7 }
				]
			}
		]
	});
});

it('показывает новые ветки и отправляет только подтверждённые группы с ключом просмотра', async () => {
	const ui = userEvent.setup();
	const onsaved = vi.fn();
	render(StockDistributionDialog, { categories: data.categories, onclose: vi.fn(), onsaved });
	expect(await screen.findByText(/Смартфон › Модуль/)).toBeInTheDocument();
	expect(screen.getByText('Матрица BOE', { exact: false })).toBeInTheDocument();
	expect(api.distributeStock).not.toHaveBeenCalled();
	await ui.click(screen.getByRole('checkbox', { name: /Смартфон/ }));
	await ui.click(screen.getByRole('button', { name: 'Распределить 1 позицию' }));
	await waitFor(() => expect(onsaved).toHaveBeenCalledOnce());
	expect(api.distributeStock).toHaveBeenCalledWith({
		token: 'seen',
		targets: [{ group_id: 12, category_id: 2 }]
	});
});

it('подставляет найденную ветку и позволяет вернуть исходный путь', async () => {
	api.stockDistribution.mockResolvedValueOnce({
		token: 'abc',
		uncategorized: 1,
		groups: [
			{
				id: 50,
				device_type: 'Ноутбук',
				part_type: 'Матрица',
				category_id: null,
				items: [{ id: 50, display_name: 'Матрица', version: 1 }]
			}
		]
	});
	const ui = userEvent.setup();
	render(StockDistributionDialog, {
		categories: data.categories,
		onclose: vi.fn(),
		onsaved: vi.fn()
	});
	expect(await screen.findByText('Ноутбуки › Матрицы')).toBeVisible();
	await ui.click(screen.getByRole('button', { name: 'Выбрать категорию' }));
	await ui.click(screen.getByRole('button', { name: 'Категория' }));
	await ui.click(await screen.findByText('По полям карточки'));
	expect(await screen.findByText('Ноутбук › Матрица')).toBeVisible();
});

it('при отказе предлагает новый просмотр без повторного применения', async () => {
	api.distributeStock.mockRejectedValueOnce(new Error());
	const onsaved = vi.fn();
	const ui = userEvent.setup();
	render(StockDistributionDialog, { categories: data.categories, onclose: vi.fn(), onsaved });
	await ui.click(await screen.findByRole('checkbox', { name: /Смартфон/ }));
	await ui.click(await screen.findByRole('button', { name: 'Распределить 1 позицию' }));
	await ui.click(await screen.findByRole('button', { name: 'Обновить список' }));
	expect(await screen.findByRole('checkbox', { name: /Смартфон/ })).not.toBeChecked();
	expect(api.stockDistribution).toHaveBeenCalledTimes(2);
	expect(api.distributeStock).toHaveBeenCalledOnce();
	expect(onsaved).not.toHaveBeenCalled();
});

it('позволяет выбрать существующую ветку вместо создания новой', async () => {
	const ui = userEvent.setup();
	const onsaved = vi.fn();
	render(StockDistributionDialog, { categories: data.categories, onclose: vi.fn(), onsaved });
	const actions = await screen.findAllByRole('button', { name: 'Выбрать категорию' });
	await ui.click(actions[1]!);
	await ui.click(screen.getByRole('button', { name: 'Категория' }));
	await ui.click(await screen.findByText('Разъёмы'));
	await ui.click(screen.getByRole('button', { name: 'Распределить 3 позиции' }));
	await waitFor(() => expect(onsaved).toHaveBeenCalledOnce());
	expect(api.distributeStock).toHaveBeenCalledWith({
		token: 'seen',
		targets: [
			{ group_id: 12, category_id: 2 },
			{ group_id: 45, category_id: 7 }
		]
	});
});
