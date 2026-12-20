import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { StockItem } from '$api/StockItem';
import { ApiError } from '#lib/api/client.js';
import { createOrderParts, type OrderPartsState } from '#lib/orders/parts.svelte.js';

const api = vi.hoisted(() => ({
	listStock: vi.fn(),
	getStockItem: vi.fn(),
	addOrderPart: vi.fn(),
	stockSummary: vi.fn().mockResolvedValue({ restock: 0 })
}));
vi.mock('#lib/api/stock.js', () => api);
const context = vi.hoisted(() => ({
	get activePoints() {
		return this.points.filter((p) => !p.archived);
	},
	points: [
		{ id: 1, name: 'Центр', archived: false },
		{ id: 2, name: 'Север', archived: false }
	]
}));
vi.mock('#lib/app/context.svelte.js', () => ({ app: context }));

import Harness from './StockPickDialogHarness.test-helper.svelte';

const item = (over: Partial<StockItem> = {}): StockItem => ({
	category_id: null,
	id: 5,
	name: 'Дисплей',
	display_name: 'Дисплей',
	device_type: '',
	part_type: '',
	brand: '',
	model: '',
	color: '',
	note: '',
	quantity: 3,
	price: 100_000,
	restock_threshold: 0,
	compatibility: [],
	needs_restock: false,
	created_at: '2026-11-24T10:00:00',
	updated_at: '2026-11-24T10:00:00',
	version: 1,
	places: [],
	balances: [{ service_point_id: null, quantity: 3, unplaced: 3, restock_threshold: null }],
	unplaced: 3,
	...over
});

const validation = (field: string, code: string) =>
	new ApiError(422, 'validation', 'Неверно', {
		code: 'validation',
		message: 'Неверно',
		fields: [{ field, code, message: 'x' }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

const partsWith = (add: OrderPartsState['add']): OrderPartsState => ({
	parts: [],
	total: 0,
	loading: false,
	error: null,
	adding: false,
	revision: 0,
	isReturning: () => false,
	load: async () => {},
	add,
	giveBack: async () => {},
	detach: () => {}
});

beforeEach(() => {
	vi.clearAllMocks();
	api.listStock.mockReset();
	context.points[1]!.archived = false;
});

describe('StockPickDialog', () => {
	it('модель, похожая на код шкафа, ищется как текст', async () => {
		api.listStock.mockResolvedValue({ items: [item()], total: 1 });
		render(Harness, { parts: partsWith(vi.fn()) });
		await screen.findByRole('button', { name: /Дисплей/ });
		await userEvent.type(screen.getByRole('searchbox', { name: 'Поиск по складу' }), 'A12');
		await waitFor(() => expect(api.listStock.mock.lastCall?.[0]).toMatchObject({ query: 'A12' }));
		expect(api.listStock.mock.lastCall?.[0]).toMatchObject({ as_text: true });
	});

	it('сбой следующей страницы виден и повторяется', async () => {
		api.listStock
			.mockResolvedValueOnce({ items: [item()], total: 2 })
			.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
			.mockResolvedValueOnce({
				items: [item({ id: 6, name: 'Шлейф', display_name: 'Шлейф' })],
				total: 2
			});
		render(Harness, { parts: partsWith(vi.fn()) });
		await userEvent.click(await screen.findByRole('button', { name: 'Показать ещё' }));
		expect(await screen.findByRole('alert')).toHaveTextContent('Склад не удалось загрузить');
		expect(screen.getByRole('button', { name: /Дисплей/ })).toBeVisible();
		expect(screen.queryByRole('button', { name: 'Показать ещё' })).toBeNull();
		await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		expect(await screen.findByRole('button', { name: /Шлейф/ })).toBeVisible();
		expect(api.listStock.mock.calls.map(([q]) => q.offset)).toEqual([0, 1, 1]);
	});

	it('не списывает три штуки при вводе 30 и Ctrl+Enter', async () => {
		const ui = userEvent.setup();
		const add = vi.fn().mockResolvedValue(undefined);
		api.listStock.mockResolvedValue({ items: [item()], total: 1 });
		render(Harness, { parts: partsWith(add) });
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		const field = screen.getByRole('textbox', { name: 'Количество' });
		await ui.clear(field);
		await ui.type(field, '30');
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(add).not.toHaveBeenCalled();
		expect(screen.getByRole('button', { name: 'Списать' })).toBeDisabled();
		expect(field).toHaveValue('30');
		expect(screen.getByText('Введите целое число от 1 до 3')).toBeVisible();
	});

	it('для заказа без точки подставляет единственную действующую точку с остатком', async () => {
		context.points[1]!.archived = true;
		const ui = userEvent.setup();
		const add = vi.fn().mockResolvedValue(undefined);
		const local = item({
			balances: [{ service_point_id: 1, quantity: 3, unplaced: 3, restock_threshold: null }]
		});
		api.listStock.mockResolvedValue({ items: [local], total: 1 });
		render(Harness, { parts: partsWith(add) });
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		expect(screen.queryByRole('combobox', { name: 'Откуда списать' })).toBeNull();
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		expect(add).toHaveBeenCalledWith(5, 1, 1);
	});

	it('предлагает остаток точки заказа и ограничивает количество именно им', async () => {
		const ui = userEvent.setup();
		const add = vi.fn().mockResolvedValue(undefined);
		const screenItem = item({
			balances: [
				{ service_point_id: 2, quantity: 2, unplaced: 2, restock_threshold: null },
				{ service_point_id: 1, quantity: 1, unplaced: 1, restock_threshold: null }
			]
		});
		api.listStock.mockResolvedValue({ items: [screenItem], total: 1 });
		render(Harness, { parts: partsWith(add), pointId: 1 });
		const row = await screen.findByRole('button', { name: /Дисплей/ });
		expect(row).toHaveTextContent('Центр · 1 шт.');
		expect(row).toHaveTextContent('Север · 2 шт.');
		await ui.click(row);
		expect(screen.getByRole('combobox', { name: 'Откуда списать' })).toHaveTextContent('Центр');
		const quantity = screen.getByRole('textbox', { name: 'Количество' });
		await ui.clear(quantity);
		await ui.type(quantity, '3');
		expect(screen.getByRole('button', { name: 'Списать' })).toBeDisabled();
		expect(add).not.toHaveBeenCalled();
		await ui.clear(quantity);
		await ui.type(quantity, '1');
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		expect(add).toHaveBeenCalledWith(5, 1, 1);
	});

	it('не списывает с другой точки до явного выбора мастера', async () => {
		const ui = userEvent.setup();
		const add = vi.fn().mockResolvedValue(undefined);
		const remote = item({
			balances: [{ service_point_id: 2, quantity: 3, unplaced: 3, restock_threshold: null }]
		});
		api.listStock.mockResolvedValue({ items: [remote], total: 1 });
		render(Harness, { parts: partsWith(add), pointId: 1 });
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		const send = screen.getByRole('button', { name: 'Списать' });
		expect(send).toBeDisabled();
		const source = screen.getByRole('combobox', { name: 'Откуда списать' });
		expect(source).toHaveTextContent('Центр · 0 шт.');
		source.focus();
		await ui.keyboard('{Enter}');
		await screen.findAllByRole('option', { hidden: true });
		await ui.keyboard('{End}{Enter}');
		expect(source).toHaveTextContent('Север · 3 шт.');
		await ui.click(send);
		expect(add).toHaveBeenCalledWith(5, 1, 2);
	});

	it('у прежнего остатка явно передаёт отсутствие точки даже для заказа с точкой', async () => {
		const ui = userEvent.setup();
		const add = vi.fn().mockResolvedValue(undefined);
		api.listStock.mockResolvedValue({ items: [item()], total: 1 });
		render(Harness, { parts: partsWith(add), pointId: 1 });
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		expect(screen.getByRole('combobox', { name: 'Откуда списать' })).toHaveTextContent(
			'Точка не указана'
		);
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		expect(add).toHaveBeenCalledWith(5, 1, 0);
	});

	it('при нехватке не заменяет выбранный источник остатком другой точки', async () => {
		const ui = userEvent.setup();
		const remote = { service_point_id: 2, quantity: 2, unplaced: 2, restock_threshold: null };
		const local = { service_point_id: 1, quantity: 1, unplaced: 1, restock_threshold: null };
		const fresh = item({ version: 2, quantity: 2, unplaced: 2, balances: [remote] });
		api.listStock
			.mockResolvedValueOnce({ items: [item({ balances: [local, remote] })], total: 1 })
			.mockResolvedValue({ items: [fresh], total: 1 });
		api.getStockItem.mockResolvedValue(fresh);
		render(Harness, {
			parts: partsWith(vi.fn().mockRejectedValue(validation('quantity', 'not_enough_stock'))),
			pointId: 1
		});
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		expect(await screen.findByRole('alert')).toHaveTextContent('осталось 0');
		expect(screen.getByRole('button', { name: 'Списать' })).toBeDisabled();
	});

	it('после нехватки обновляет и выбранную позицию, и соседнюю строку', async () => {
		const ui = userEvent.setup();
		const other = item({ id: 6, display_name: 'Стекло' });
		const empty = item({ quantity: 0, unplaced: 0, balances: [] });
		api.listStock
			.mockResolvedValueOnce({ items: [item(), other], total: 2 })
			.mockResolvedValue({ items: [empty, { ...other, quantity: 1 }], total: 2 });
		api.getStockItem.mockResolvedValue(empty);
		render(Harness, {
			parts: partsWith(vi.fn().mockRejectedValue(validation('quantity', 'not_enough_stock')))
		});
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		expect(await screen.findByRole('alert')).toHaveTextContent('осталось 0');
		expect(await screen.findByRole('button', { name: /Стекло 1 шт/ })).toBeEnabled();
		expect(screen.getByRole('button', { name: /Дисплей 0 шт/ })).toBeDisabled();
	});

	it('повторное открытие не принимает позднее сообщение о пропаже позиции', async () => {
		const ui = userEvent.setup();
		const late = Promise.withResolvers<StockItem>();
		api.listStock.mockResolvedValue({ items: [item()], total: 1 });
		api.getStockItem.mockReturnValueOnce(late.promise);
		render(Harness, {
			parts: partsWith(vi.fn().mockRejectedValue(validation('quantity', 'not_enough_stock')))
		});
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		await waitFor(() => expect(api.getStockItem).toHaveBeenCalled());
		await ui.click(screen.getByRole('button', { name: 'Отмена' }));
		const reopen = await screen.findByRole('button', { name: 'Подобрать' });
		await waitFor(() => expect(getComputedStyle(reopen).pointerEvents).not.toBe('none'));
		await ui.click(reopen);
		await waitFor(() => expect(api.listStock).toHaveBeenCalledTimes(2));
		late.reject(new ApiError(404, 'not_found', 'Нет позиции', null));
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(screen.queryByText('Позицию удалили')).toBeNull();
		expect(screen.getByRole('button', { name: 'Списать' })).toBeDisabled();
	});
	it('does not say «Ничего не нашлось» while the search is still on its way', async () => {
		let answer!: (v: unknown) => void;
		api.listStock.mockReturnValue(new Promise((r) => (answer = r)));
		render(Harness, { parts: partsWith(async () => {}) });
		expect(screen.queryByText(/Ничего не нашлось/)).toBeNull();
		await waitFor(() => expect(api.listStock).toHaveBeenCalled());
		expect(screen.queryByText(/Ничего не нашлось/)).toBeNull();
		answer({ items: [], total: 0 });
		expect(await screen.findByText(/Ничего не нашлось/)).toBeInTheDocument();
	});

	it('a position deleted meanwhile is told and the list is read again without it', async () => {
		const ui = userEvent.setup();
		api.listStock.mockResolvedValueOnce({ items: [item()], total: 1 });
		api.listStock.mockResolvedValue({ items: [], total: 0 });
		const add = vi.fn().mockRejectedValue(validation('stock_item_id', 'deleted'));
		render(Harness, { parts: partsWith(add) });
		await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
		await ui.click(screen.getByRole('button', { name: 'Списать' }));
		expect(await screen.findByText('Позицию удалили')).toBeInTheDocument();
		await waitFor(() => expect(api.listStock).toHaveBeenCalledTimes(2));
		expect(screen.queryByRole('button', { name: /Дисплей/ })).toBeNull();
		expect(screen.getByTestId('open')).toHaveTextContent('true');
	});
});

it('ограничивает поиск устройством, сбрасывает выбор, оставляет ноль видимым', async () => {
	const ui = userEvent.setup();
	const add = vi.fn();
	const compatibility = [{ brand: 'Лира', model: 'Z5' }];
	const empty = item({ quantity: 0, unplaced: 0, balances: [], compatibility });
	api.listStock
		.mockResolvedValueOnce({ items: [item()], total: 1 })
		.mockResolvedValue({ items: [empty], total: 1 });
	render(Harness, { parts: partsWith(add), brand: ' Лира ', model: ' Z5 ' });
	await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
	const send = screen.getByRole('button', { name: 'Списать' });
	expect(send).toBeEnabled();
	expect(screen.getByRole('radio', { name: 'Весь склад' })).toBeChecked();
	expect(api.listStock.mock.calls[0]![0].model).toBeUndefined();
	await ui.click(screen.getByRole('radio', { name: 'Для Лира Z5' }));
	expect(send).toBeDisabled();
	await ui.type(screen.getByRole('searchbox'), 'Дис');
	await waitFor(() =>
		expect(api.listStock.mock.calls.at(-1)?.[0]).toMatchObject({
			query: 'Дис',
			model: 'Z5',
			brand: 'Лира'
		})
	);
	const row = await screen.findByRole('button', { name: /Дисплей 0 шт/ });
	expect(row).toBeDisabled();
	expect(row).toHaveTextContent('Лира Z5');
	await ui.click(send);
	expect(add).not.toHaveBeenCalled();
	await ui.click(screen.getByRole('radio', { name: 'Весь склад' }));
	await waitFor(() => expect(api.listStock.mock.calls.at(-1)?.[0].model).toBeUndefined());
	expect(api.listStock.mock.calls.at(-1)?.[0].query).toBe('Дис');
});

it('при уточнении поиска сразу сбрасывает выбор, в том числе для Ctrl+Enter', async () => {
	const ui = userEvent.setup();
	const add = vi.fn();
	const answer = Promise.withResolvers<{ items: StockItem[]; total: number }>();
	api.listStock
		.mockResolvedValueOnce({ items: [item()], total: 1 })
		.mockReturnValue(answer.promise);
	render(Harness, { parts: partsWith(add) });
	await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
	const send = screen.getByRole('button', { name: 'Списать' });
	expect(send).toBeEnabled();
	await ui.type(screen.getByRole('searchbox'), 'Стекло');
	expect(send).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	await waitFor(() => expect(api.listStock).toHaveBeenCalledTimes(2));
	answer.resolve({ items: [item({ id: 8, display_name: 'Стекло' })], total: 1 });
	const row = await screen.findByRole('button', { name: /Стекло/ });
	expect(send).toBeDisabled();
	await ui.click(send);
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(add).not.toHaveBeenCalled();
	await ui.click(row);
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(add).toHaveBeenCalledExactlyOnceWith(8, 1, 0);
});

it('не разрешает изменить поиск или повторить списание до ответа', async () => {
	const ui = userEvent.setup();
	const pending = Promise.withResolvers<{ parts: []; total: number }>();
	api.listStock.mockResolvedValue({ items: [item()], total: 1 });
	api.addOrderPart.mockReturnValueOnce(pending.promise);
	render(Harness, { parts: createOrderParts(12) });
	await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
	const send = screen.getByRole('button', { name: 'Списать' });
	await ui.click(send);
	expect(screen.getByRole('searchbox')).toBeDisabled();
	await ui.click(send);
	await ui.keyboard('{Control>}{Enter}{/Control}');
	pending.resolve({ parts: [], total: 0 });
	await waitFor(() => expect(screen.getByTestId('open')).toHaveTextContent('false'));
	expect(api.addOrderPart).toHaveBeenCalledTimes(1);
});

it('не списывает скрытую позицию после обновления остатка при нехватке', async () => {
	const ui = userEvent.setup();
	const add = vi.fn().mockRejectedValue(validation('quantity', 'not_enough_stock'));
	const fresh = Promise.withResolvers<StockItem>();
	api.listStock
		.mockResolvedValueOnce({ items: [item()], total: 1 })
		.mockResolvedValue({ items: [], total: 0 });
	api.getStockItem.mockReturnValueOnce(fresh.promise);
	render(Harness, { parts: partsWith(add) });
	await ui.click(await screen.findByRole('button', { name: /Дисплей/ }));
	const quantity = screen.getByRole('textbox', { name: 'Количество' });
	await ui.clear(quantity);
	await ui.type(quantity, '3');
	const send = screen.getByRole('button', { name: 'Списать' });
	await ui.click(send);
	expect(send).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	fresh.resolve(
		item({
			version: 2,
			quantity: 1,
			unplaced: 1,
			balances: [{ service_point_id: null, quantity: 1, unplaced: 1, restock_threshold: null }]
		})
	);
	await screen.findByText(/Ничего не нашлось/);
	expect(send).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(add).toHaveBeenCalledTimes(1);
});

it('без модели фильтр недоступен даже при заполненном бренде', async () => {
	api.listStock.mockResolvedValue({ items: [item()], total: 1 });
	render(Harness, { parts: partsWith(vi.fn()), brand: 'Лира', model: ' ' });
	await screen.findByRole('button', { name: /Дисплей/ });
	expect(screen.queryByRole('radio')).toBeNull();
	expect(api.listStock.mock.calls.at(-1)?.[0].brand).toBeUndefined();
});
