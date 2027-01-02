import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
import { layers } from '#lib/design/layers.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { openPreview } from '#lib/print/print.svelte.js';
import { access } from '../catalog/offers.test-helper.js';
import { rack, stockItem } from '../places.test-helper.js';

const api = vi.hoisted(() => ({
	deleteStockRack: vi.fn(),
	watchListChanges: vi.fn<(topic: string, callback: () => void) => () => void>(() => () => {}),
	reorderStockRacks: vi.fn(),
	listStockRacks: vi.fn(),
	putStock: vi.fn(),
	listStock: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
vi.mock('#lib/print/print.svelte.js', () => ({ openPreview: vi.fn() }));
import StockMap from './StockMapHarness.test-helper.svelte';

const current = { ...rack(1, 'A', 1, 2), service_point_id: 1 };
const other = { ...rack(2, 'B', 1, 2), service_point_id: 2 };
const points = [POINTS[0]!, { ...POINTS[1]!, name: 'Север' }, { ...POINTS[0]!, id: 3, name: 'Юг' }];
const props = () => ({
	query: { restock: true },
	point: 1,
	cell: { rack_id: 2, shelf: 1, cell: 2 },
	canEdit: false,
	onpoint: vi.fn(),
	oncell: vi.fn(),
	onopenitem: vi.fn()
});

beforeEach(() => {
	vi.clearAllMocks();
	api.listStockRacks.mockReset();
	access(['stock_view', 'stock_edit'], points);
});

function refresh() {
	api.watchListChanges.mock.calls.find(([key]) => key === 'stock')![1]();
}

it('печатает одну ячейку под курсором, не открывая её и не предлагая размещение без права', async () => {
	api.listStockRacks.mockResolvedValue([current]);
	const oncell = vi.fn();
	render(StockMap, { ...props(), query: {}, cell: null, oncell });
	await fireEvent.contextMenu(await screen.findByText('A-2'));
	const menu = menuRuntime.current;
	expect(menu?.section).toBe('cells');
	expect(menu!.items.some((item) => item.label === 'Положить сюда…')).toBe(false);
	expect(menu!.items.some((item) => item.label === 'Скопировать содержимое')).toBe(false);
	await menuRuntime.select(
		menu!,
		menu!.items.find((item) => item.label === 'Напечатать наклейку ячейки…')!
	);
	expect(openPreview).toHaveBeenCalledExactlyOnceWith('cell_sticker', {
		rackId: 1,
		code: 'A-2',
		shelf: 1,
		cell: 2
	});
	expect(oncell).not.toHaveBeenCalled();
	expect(api.listStock).not.toHaveBeenCalled();
});

async function openPlacement(scoped = false) {
	const ui = userEvent.setup();
	const another = { ...rack(3, 'C', 1, 2), service_point_id: 3 };
	api.listStockRacks.mockResolvedValueOnce([current, another]);
	api.listStock.mockResolvedValue({ items: [stockItem()], total: 1, place: null });
	const query = scoped ? { service_point_id: 1 } : {};
	const { rerender } = render(StockMap, { ...props(), query, cell: null, canEdit: true });
	const button = await screen.findByRole('button', { name: /^A-1,/ });
	await fireEvent.keyDown(button, { key: 'F10', shiftKey: true });
	const menu = menuRuntime.current;
	expect(menu?.section).toBe('cells');
	await menuRuntime.select(
		menu!,
		menu!.items.find((item) => item.label === 'Положить сюда…')!
	);
	const dialog = await screen.findByRole('dialog', { name: 'Положить в ячейку A-1' });
	const input = screen.getByRole('combobox', { name: 'Позиция' });
	await ui.click(input);
	await waitFor(() => expect(document.querySelector('[data-combobox-item]')).not.toBeNull());
	await ui.click(document.querySelector('[data-combobox-item]')!);
	expect(input).toHaveValue('Дисплей iPhone · Арт. 7');
	expect(screen.getByRole('button', { name: 'Положить' })).toBeEnabled();
	expect(layers.topKind).toBe('modal');
	return { dialog, input, rerender, ui };
}

async function updateMap() {
	vi.useFakeTimers();
	try {
		refresh();
		await vi.advanceTimersByTimeAsync(300);
		expect(api.listStockRacks).toHaveBeenCalledTimes(2);
	} finally {
		vi.useRealTimers();
	}
}

it('сохраняет выбранную позицию после обновления содержимого ячейки на той же точке', async () => {
	const { dialog, input } = await openPlacement();
	api.listStockRacks.mockResolvedValueOnce([
		{ ...current, cells: current.cells.map((c) => ({ ...c, positions: 1 })) }
	]);
	await updateMap();
	expect(dialog).toBeInTheDocument();
	expect(input).toHaveValue('Дисплей iPhone · Арт. 7');
	expect(layers.topKind).toBe('modal');
});

it.each([
	['перенос шкафа за пределы точки', 'move', true],
	['перенос на видимую точку', 'move', false],
	['архивация точки', 'archive', false],
	['смена вкладки карты', 'tab', false]
] as const)('отменяет размещение в ячейке и освобождает окно — %s', async (_, change, scoped) => {
	const { dialog, rerender, ui } = await openPlacement(scoped);
	if (change === 'move') {
		api.listStockRacks.mockResolvedValueOnce([{ ...current, service_point_id: 3 }]);
		await updateMap();
	} else if (change === 'archive') {
		access(
			['stock_view', 'stock_edit'],
			points.map((p) => (p.id === 1 ? { ...p, archived: true } : p))
		);
	} else await rerender({ point: 3 });
	await tick();
	expect(dialog).not.toBeInTheDocument();
	expect(layers.blocking).toBe(false);
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(api.putStock).not.toHaveBeenCalled();
});

it('сбой фонового обновления оставляет карту и предлагает повтор', async () => {
	api.listStockRacks
		.mockResolvedValueOnce([current])
		.mockRejectedValueOnce(new Error())
		.mockResolvedValueOnce([other]);
	render(StockMap, { ...props(), cell: null, canEdit: true });
	const group = await screen.findByRole('group', { name: 'Ячейки шкафа A' });
	refresh();
	const retry = await screen.findByRole('button', { name: ru.common.retry });
	expect(group).toBeVisible();
	await userEvent.click(retry);
	expect(await screen.findByRole('group', { name: 'Ячейки шкафа B' })).toBeVisible();
	expect(group).not.toBeInTheDocument();
});

it('после запрета доступа убирает шкафы и ячейки', async () => {
	api.listStockRacks
		.mockResolvedValueOnce([current, other])
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права', null));
	api.listStock.mockResolvedValue({ items: [stockItem()], total: 1 });
	render(StockMap, { ...props(), canEdit: true });
	await screen.findByRole('dialog', { name: 'Ячейка B-2' });
	refresh();
	await screen.findByText(ru.stock.map.loadFailed);
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(screen.queryByRole('switch')).toBeNull();
	expect(screen.queryByRole('radio')).toBeNull();
});

it.each([
	{ point: null, query: {}, name: 'Центр' },
	{ point: 'none' as const, query: { service_point_id: 0 }, name: 'Без точки' }
])('новому шкафу предлагает точку, показанную на карте — $name', async ({ point, query, name }) => {
	api.listStockRacks.mockResolvedValue([current, rack(3, 'C', 1, 2)]);
	render(StockMap, { ...props(), cell: null, point, query, canEdit: true });
	await userEvent.click(await screen.findByRole('switch', { name: 'Изменить расстановку' }));
	await userEvent.click(screen.getByRole('button', { name: 'Добавить шкаф' }));
	expect(await screen.findByRole('combobox', { name: 'Точка' })).toHaveTextContent(name);
});

it('следующая перестановка ждёт записи и строится по новому порядку', async () => {
	const rows = ['A', 'B', 'C'].map((code, index) => rack(index + 1, code, 1, 1));
	api.listStockRacks.mockResolvedValueOnce(rows).mockReturnValue(new Promise(() => {}));
	const write = Promise.withResolvers<void>();
	api.reorderStockRacks.mockReturnValueOnce(write.promise).mockResolvedValueOnce(undefined);
	render(StockMap, { ...props(), point: null, cell: null, canEdit: true });
	await userEvent.click(await screen.findByRole('switch', { name: 'Изменить расстановку' }));
	const down = () => screen.getByRole('button', { name: 'Ниже: шкаф A' });
	await userEvent.click(down());
	expect(down()).toBeDisabled();
	expect(screen.getByRole('button', { name: 'Выше: шкаф B' })).toBeDisabled();
	await userEvent.click(down());
	expect(api.reorderStockRacks).toHaveBeenCalledExactlyOnceWith([2, 1, 3], [1, 2, 3]);
	write.resolve();
	await waitFor(() => expect(api.listStockRacks).toHaveBeenCalledTimes(2));
	refresh();
	await waitFor(() => expect(down()).toBeEnabled());
	expect(
		screen
			.getAllByRole('group', { name: /Ячейки шкафа/ })
			.map((el) => el.getAttribute('aria-label'))
	).toEqual(['Ячейки шкафа B', 'Ячейки шкафа A', 'Ячейки шкафа C']);
	await userEvent.click(down());
	expect(api.reorderStockRacks).toHaveBeenNthCalledWith(2, [2, 3, 1], [2, 1, 3]);
});

const matchingOther = {
	...other,
	cells: other.cells.map((c) => ({ ...c, found: c.cell === 1 }))
};

it('при выборе точки оставляет обе кнопки, показывает и считает только её ячейки', async () => {
	api.listStockRacks.mockResolvedValue([current, matchingOther]);
	render(StockMap, {
		...props(),
		cell: null,
		point: 2,
		query: { service_point_id: 2, category_id: 17 }
	});
	expect(await screen.findByRole('group', { name: 'Ячейки шкафа B' })).toBeVisible();
	expect(screen.queryByRole('group', { name: 'Ячейки шкафа A' })).toBeNull();
	expect(screen.getByRole('radio', { name: 'Север (в архиве) · 1' })).toBeChecked();
	expect(screen.getByRole('radio', { name: 'Центр' })).not.toBeChecked();
	expect(screen.getByText('Найдено ячеек · 1')).toBeVisible();
});

it('поиск во всех точках выбирает шкаф с совпадением и обновляет кнопки при удалении шкафа', async () => {
	api.listStockRacks
		.mockResolvedValueOnce([current, matchingOther])
		.mockResolvedValueOnce([current]);
	const { rerender } = render(StockMap, {
		...props(),
		cell: null,
		point: null,
		query: { query: 'матрица' }
	});
	expect(await screen.findByRole('group', { name: 'Ячейки шкафа B' })).toBeVisible();
	expect(screen.getByRole('radio', { name: 'Север (в архиве) · 1' })).toBeChecked();
	await rerender({ query: {} });
	expect(await screen.findByRole('group', { name: 'Ячейки шкафа A' })).toBeVisible();
	expect(screen.queryByRole('radiogroup')).toBeNull();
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
			expect.objectContaining({ place: 'B-2', restock: true }),
			expect.any(AbortSignal)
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
it('открывает ячейку с выбранной веткой и предлагает перейти к остаткам без места', async () => {
	api.listStockRacks.mockResolvedValue([current, other]);
	api.listStock.mockImplementation(async (q) => ({
		items: [],
		total: q.unplaced_only ? 2 : 0,
		place: q.place
	}));
	const onavailability = vi.fn();
	render(StockMap, { ...props(), query: { category_id: 17 }, onavailability });
	await waitFor(() =>
		expect(api.listStock).toHaveBeenCalledWith(
			expect.objectContaining({ category_id: 17, place: 'B-2' }),
			expect.any(AbortSignal)
		)
	);
	await userEvent.click(await screen.findByRole('button', { name: /Без ячейки.*2/ }));
	expect(onavailability).toHaveBeenCalledWith('unplaced');
});

it('считает ячейки на всех точках и позиции без остатка с учётом поиска и «Докупить»', async () => {
	const matching = [current, other].map((r) => ({
		...r,
		cells: r.cells.map((c) => ({ ...c, found: c.cell === 1 }))
	}));
	api.listStockRacks.mockResolvedValue(matching);
	api.listStock.mockImplementation(async (q) => ({ total: q.out_of_stock ? 3 : 0 }));
	const query = { uncategorized: true, query: 'матрица', as_text: true, restock: true };
	const onavailability = vi.fn();
	const { rerender } = render(StockMap, { ...props(), cell: null, query, onavailability });
	expect(await screen.findByText(/Найдено ячеек во всех точках.*2/)).toBeInTheDocument();
	expect(api.listStock).toHaveBeenCalledWith(
		{ ...query, unplaced_only: true, limit: 1 },
		expect.any(AbortSignal)
	);
	expect(api.listStock).toHaveBeenCalledWith(
		{ ...query, out_of_stock: true, limit: 1 },
		expect.any(AbortSignal)
	);
	expect(screen.queryByRole('button', { name: /Без ячейки/ })).toBeNull();
	await userEvent.click(await screen.findByRole('button', { name: /Нет в наличии.*3/ }));
	expect(onavailability).toHaveBeenCalledWith('empty');
	await rerender({ query: {} });
	expect(screen.queryByText(/Найдено ячеек/)).toBeNull();
	expect(screen.queryByRole('button', { name: /Нет в наличии/ })).toBeNull();
	expect(api.listStock).toHaveBeenCalledTimes(2);
});

it('поздние ответы другой ветки не меняют счётчики и содержимое ячейки', async () => {
	const late = Promise.withResolvers<void>();
	api.listStockRacks.mockResolvedValue([other]);
	api.listStock.mockImplementation(async (q) => {
		if (q.category_id === 1) await late.promise;
		return { items: q.category_id === 1 ? [stockItem()] : [], total: q.category_id };
	});
	const { rerender } = render(StockMap, {
		...props(),
		query: { category_id: 1 },
		onavailability: vi.fn()
	});
	await waitFor(() =>
		expect(api.listStock).toHaveBeenCalledWith(
			expect.objectContaining({ place: 'B-2', category_id: 1 }),
			expect.any(AbortSignal)
		)
	);
	await rerender({ query: { category_id: 2 } });
	expect(await screen.findByText('В ячейке нет подходящих позиций')).toBeInTheDocument();
	expect(await screen.findByRole('button', { name: /Нет в наличии.*2/ })).toBeInTheDocument();
	late.resolve();
	await tick();
	await tick();
	expect(screen.getByRole('button', { name: /Без ячейки.*2/ })).toBeInTheDocument();
	expect(screen.queryByText('Дисплей iPhone')).toBeNull();
});

it('сбой подсчёта остатков не скрывает карту и допускает повторную загрузку', async () => {
	api.listStockRacks.mockResolvedValue([current]);
	api.listStock.mockRejectedValueOnce(new Error()).mockResolvedValue({ total: 4 });
	render(StockMap, { ...props(), query: { category_id: 1 }, cell: null, onavailability: vi.fn() });
	expect(await screen.findByText('Не удалось загрузить остатки')).toBeInTheDocument();
	expect(screen.getByRole('group', { name: 'Ячейки шкафа A' })).toBeInTheDocument();
	await userEvent.click(screen.getByRole('button', { name: /Повторить/ }));
	expect(await screen.findByRole('button', { name: /Нет в наличии.*4/ })).toBeInTheDocument();
});

it('показывает всю ячейку локально и восстанавливает фильтр при смене категории', async () => {
	const ui = userEvent.setup();
	api.listStockRacks.mockResolvedValue([other]);
	api.listStock.mockImplementation(async (q) => {
		const items = q.place && !q.uncategorized && !q.category_id && !q.restock ? [stockItem()] : [];
		return { items, total: items.length };
	});
	const { rerender } = render(StockMap, {
		...props(),
		query: { uncategorized: true, restock: true }
	});
	expect(await screen.findByText('В ячейке нет подходящих позиций')).toBeInTheDocument();
	expect(api.listStock).toHaveBeenCalledWith(
		expect.objectContaining({ place: 'B-2', uncategorized: true, restock: true }),
		expect.any(AbortSignal)
	);
	await ui.click(screen.getByRole('button', { name: 'Показать всё' }));
	expect(await screen.findByText('Дисплей iPhone')).toBeInTheDocument();
	await ui.click(screen.getByRole('button', { name: 'По фильтру' }));
	expect(await screen.findByText('В ячейке нет подходящих позиций')).toBeInTheDocument();
	await ui.click(screen.getByRole('button', { name: 'Показать всё' }));
	await rerender({ query: { category_id: 7 } });
	expect(await screen.findByText('В ячейке нет подходящих позиций')).toBeInTheDocument();
	expect(api.listStock).toHaveBeenCalledWith(
		expect.objectContaining({ place: 'B-2', category_id: 7 }),
		expect.any(AbortSignal)
	);
});

it('у точки без шкафов показывает переход в её список без ячеек вместо чужих шкафов', async () => {
	api.listStockRacks.mockResolvedValue([other, rack(3, 'C', 1, 2)]);
	api.listStock.mockImplementation(async (q) => ({ total: q.unplaced_only ? 3 : 0 }));
	const onavailability = vi.fn();
	render(StockMap, {
		...props(),
		cell: null,
		query: { service_point_id: 1 },
		onavailability,
		canEdit: true
	});
	expect(await screen.findByText('На этой точке шкафов нет')).toBeInTheDocument();
	expect(screen.queryByRole('group', { name: 'Ячейки шкафа B' })).toBeNull();
	expect(screen.getByRole('radio', { name: 'Север (в архиве)' })).not.toBeChecked();
	expect(screen.getByRole('radio', { name: 'Без точки' })).not.toBeChecked();
	await userEvent.click(await screen.findByRole('button', { name: /Без ячейки.*3/ }));
	expect(onavailability).toHaveBeenCalledWith('unplaced');
	expect(api.listStock).toHaveBeenCalledWith(
		expect.objectContaining({ service_point_id: 1, unplaced_only: true }),
		expect.any(AbortSignal)
	);
	await userEvent.click(screen.getByRole('button', { name: 'Добавить шкаф' }));
	expect(await screen.findByRole('combobox', { name: 'Точка' })).toHaveTextContent('Центр');
});

it('сравнивает запасы в ячейке с порогом выбранной точки', async () => {
	api.listStockRacks.mockResolvedValue([current]);
	api.listStock.mockResolvedValue({ items: [], total: 0 });
	render(StockMap, {
		...props(),
		cell: { rack_id: 1, shelf: 1, cell: 1 },
		query: { service_point_id: 1, restock: true }
	});
	await waitFor(() =>
		expect(api.listStock).toHaveBeenCalledWith(
			expect.objectContaining({
				place: 'A-1',
				restock: true,
				service_point_id: 1
			}),
			expect.any(AbortSignal)
		)
	);
});

it('объединяет события двух подписок, а смену фильтра обрабатывает сразу и отменяет прошлые запросы', async () => {
	vi.useFakeTimers();
	try {
		api.listStockRacks.mockResolvedValue([current]);
		api.listStock.mockResolvedValue({ items: [], total: 0 });
		const { rerender, unmount } = render(StockMap, {
			...props(),
			cell: null,
			query: { category_id: 1 },
			onavailability: vi.fn()
		});
		await tick();
		expect(api.listStockRacks).toHaveBeenCalledTimes(1);
		const change = (topic: string) =>
			api.watchListChanges.mock.calls.find(([key]) => key === topic)![1]();
		for (const topic of ['order', 'stock', 'order', 'stock', 'stock']) {
			change(topic);
			await vi.advanceTimersByTimeAsync(20);
		}
		await vi.advanceTimersByTimeAsync(200);
		expect(api.listStockRacks).toHaveBeenCalledTimes(2);
		const signal = api.listStockRacks.mock.calls[1]![1];
		expect(signal).toBeInstanceOf(AbortSignal);
		expect(signal.aborted).toBe(false);
		expect(api.listStock).toHaveBeenCalledTimes(4);
		for (const [, requestSignal] of api.listStock.mock.calls.slice(-2)) {
			expect(requestSignal).toBe(signal);
		}
		change('stock');
		await rerender({ query: { category_id: 2 } });
		expect(signal.aborted).toBe(true);
		expect(api.listStockRacks).toHaveBeenCalledTimes(3);
		await vi.advanceTimersByTimeAsync(500);
		expect(api.listStockRacks).toHaveBeenCalledTimes(3);
		change('order');
		unmount();
		expect(api.listStockRacks.mock.calls[2]![1].aborted).toBe(true);
		await vi.advanceTimersByTimeAsync(500);
		expect(api.listStockRacks).toHaveBeenCalledTimes(3);
	} finally {
		vi.useRealTimers();
	}
});
