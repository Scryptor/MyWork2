import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { place, rack, stockItem } from '#lib/stock/places.test-helper.js';
import ScanDialog from './ScanDialog.svelte';

const api = vi.hoisted(() => ({
	listStockRacks: vi.fn(),
	getStockItem: vi.fn(),
	putStock: vi.fn(),
	moveStock: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/app/context.svelte.js', async () => {
	const { POINTS } = await import('#lib/app/fixtures.test-helper.js');
	return { app: { points: POINTS } };
});

beforeEach(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
	vi.resetAllMocks();
	api.listStockRacks.mockResolvedValue([rack(2, 'B', 2, 4)]);
	api.getStockItem.mockResolvedValue(stockItem());
});

function open(canViewStock = true, canEditStock = true) {
	const ui = userEvent.setup();
	const onitem = vi.fn(),
		onorder = vi.fn(),
		onmoved = vi.fn();
	render(ScanDialog, { open: true, canViewStock, canEditStock, onitem, onorder, onmoved });
	const enter = async (name: string, value: string) => {
		const field = await screen.findByRole('textbox', { name });
		await ui.clear(field);
		await ui.type(field, value + '{Enter}');
	};
	const move = async () => {
		await ui.click(screen.getByRole('radio', { name: 'Переместить' }));
		await enter('Код ячейки', 'B-2-4');
		await enter('Артикул', '7');
		await screen.findByText('Дисплей iPhone');
	};
	return { ui, enter, move, onitem, onorder, onmoved };
}

const confirm = () => screen.getByRole('button', { name: 'Переместить' });
const to = { rack_id: 2, shelf: 2, cell: 4 };

it.each([true, false])(
	'не перемещает больше доступного, источник в ячейке — %s',
	async (fromCell) => {
		const unplaced = fromCell ? 0 : 5;
		api.getStockItem.mockResolvedValue(
			stockItem({
				unplaced,
				places: fromCell ? [place('B-1-2', 5, 2, 1, 2)] : [],
				balances: [{ service_point_id: null, quantity: 5, unplaced, restock_threshold: null }]
			})
		);
		const { ui, move } = open();
		await move();
		expect(confirm()).toBeEnabled();
		const field = screen.getByLabelText('Количество');
		await ui.clear(field);
		await ui.type(field, '51');
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(confirm()).toBeDisabled();
		expect(field).toHaveValue('51');
		expect(field).toHaveAttribute('aria-invalid', 'true');
		expect(api.moveStock).not.toHaveBeenCalled();
		expect(api.putStock).not.toHaveBeenCalled();
	}
);

it('без доступа к видеопотоку сразу предлагает ручной поиск без неработающей кнопки камеры', async () => {
	const { enter, onorder } = open();
	expect(await screen.findByText(/Камера недоступна/)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Включить камеру' })).toBeNull();
	await enter('Штрихкод или номер заказа', '143');
	expect(onorder).toHaveBeenCalledWith({ kind: 'order', id: 143 });
});

it('показывает каждую точку без ячейки отдельно и передаёт выбранный источник', async () => {
	const item = stockItem({
		balances: [
			{ service_point_id: 1, quantity: 3, unplaced: 3, restock_threshold: null },
			{ service_point_id: null, quantity: 2, unplaced: 2, restock_threshold: null }
		]
	});
	api.getStockItem.mockResolvedValue(item);
	api.putStock.mockResolvedValue(stockItem({ unplaced: 4, places: [place('B-2-4', 1)] }));
	const { ui, move } = open();
	await move();
	expect(confirm()).toBeDisabled();
	await ui.click(screen.getByRole('combobox', { name: 'Откуда' }));
	await ui.click(await screen.findByText(/Центр.*3 шт./));
	await ui.click(confirm());
	expect(api.putStock).toHaveBeenCalledExactlyOnceWith(7, {
		version: 1,
		place: to,
		quantity: 1,
		service_point_id: 1
	});
});

it('без доступа к складу остаётся только поиск заказа', async () => {
	const { enter, onorder } = open(false, false);
	expect(screen.queryByRole('radio', { name: 'Товар' })).not.toBeInTheDocument();
	expect(screen.queryByRole('radio', { name: 'Переместить' })).not.toBeInTheDocument();
	await enter('Штрихкод или номер заказа', '0200000000011');
	expect(onorder).toHaveBeenCalledWith({ kind: 'barcode', value: '200000000011' });
	expect(api.getStockItem).not.toHaveBeenCalled();
});

it('с правом просмотра можно открыть товар по артикулу, без перемещения', async () => {
	const { ui, enter, onitem } = open(true, false);
	expect(screen.queryByRole('radio', { name: 'Переместить' })).not.toBeInTheDocument();
	await ui.click(screen.getByRole('radio', { name: 'Товар' }));
	await enter('Артикул', 'B-2-1');
	expect(api.getStockItem).not.toHaveBeenCalled();
	await enter('Артикул', '7');
	expect(onitem).toHaveBeenCalledWith(7);
});

it('после двух кодов и до подтверждения ничего не записывает, по умолчанию кладёт одну штуку', async () => {
	api.getStockItem.mockResolvedValue(
		stockItem({
			balances: [{ service_point_id: null, quantity: 5, unplaced: 5, restock_threshold: null }]
		})
	);
	const { ui, move, onmoved } = open();
	api.putStock.mockResolvedValue(stockItem({ unplaced: 4, places: [place('B-2-4', 1)] }));
	await move();
	expect(api.putStock).not.toHaveBeenCalled();
	expect(api.moveStock).not.toHaveBeenCalled();
	expect(screen.getByLabelText('Количество')).toHaveValue('1');
	await ui.click(confirm());
	await waitFor(() => expect(onmoved).toHaveBeenCalledOnce());
	expect(api.putStock).toHaveBeenCalledExactlyOnceWith(7, {
		version: 1,
		place: to,
		quantity: 1,
		service_point_id: 0
	});
});

it('при нескольких источниках просит выбрать и берёт только из выбранной ячейки', async () => {
	api.getStockItem.mockResolvedValue(
		stockItem({ unplaced: 2, places: [place('B-1-2', 3, 2, 1, 2)] })
	);
	api.moveStock.mockResolvedValue(
		stockItem({ unplaced: 2, places: [place('B-1-2', 1, 2, 1, 2), place('B-2-4', 2)] })
	);
	const { ui, move } = open();
	await move();
	expect(confirm()).toBeDisabled();
	await ui.click(screen.getByRole('combobox', { name: 'Откуда' }));
	// jsdom не размещает всплывающий список, видимый текст остаётся в скрытой опции.
	await ui.click(await screen.findByText(/B-1-2/));
	await ui.click(screen.getByRole('button', { name: 'Больше' }));
	await ui.click(confirm());
	expect(api.moveStock).toHaveBeenCalledExactlyOnceWith(7, {
		version: 1,
		from: { rack_id: 2, shelf: 1, cell: 2 },
		to,
		quantity: 2
	});
	expect(api.putStock).not.toHaveBeenCalled();
});

it('при нулевом остатке не предлагает подтверждение', async () => {
	api.getStockItem.mockResolvedValue(stockItem({ quantity: 0, unplaced: 0 }));
	const { move } = open();
	await move();
	expect(screen.getByText('Остатка нет — класть нечего')).toBeInTheDocument();
	expect(screen.queryByRole('button', { name: 'Переместить' })).not.toBeInTheDocument();
});

it('не принимает ячейку на архивной точке', async () => {
	api.listStockRacks.mockResolvedValue([{ ...rack(2, 'B', 2, 4), service_point_id: 2 }]);
	const { ui, enter } = open();
	await ui.click(screen.getByRole('radio', { name: 'Переместить' }));
	await enter('Код ячейки', 'B-2-4');
	expect(await screen.findByText(/Точка в архиве/)).toBeInTheDocument();
	expect(screen.getByRole('textbox', { name: 'Код ячейки' })).toBeInTheDocument();
	expect(api.getStockItem).not.toHaveBeenCalled();
});

it('если точка шкафа изменилась, запрашивает скан заново', async () => {
	const { ui, move } = open();
	await move();
	api.listStockRacks.mockResolvedValue([{ ...rack(2, 'B', 2, 4), service_point_id: 1 }]);
	await ui.click(confirm());
	expect(await screen.findByRole('textbox', { name: 'Код ячейки' })).toBeInTheDocument();
	expect(api.putStock).not.toHaveBeenCalled();
});

it('если адрес ячейки уже присвоен другому шкафу, запрашивает скан заново', async () => {
	const { ui, move } = open();
	await move();
	api.listStockRacks.mockResolvedValue([rack(3, 'B', 2, 4)]);
	await ui.click(confirm());
	expect(await screen.findByRole('textbox', { name: 'Код ячейки' })).toBeInTheDocument();
	expect(api.putStock).not.toHaveBeenCalled();
});

it('после отказа обновляет остаток и не повторяет запись', async () => {
	api.putStock.mockImplementation(async () => {
		api.getStockItem.mockResolvedValue(stockItem({ quantity: 0, unplaced: 0 }));
		throw new ApiError(422, 'validation', 'Остаток изменился', null);
	});
	const { ui, move, onmoved } = open();
	await move();
	await ui.click(confirm());
	expect(await screen.findByText('Остатка нет — класть нечего')).toBeInTheDocument();
	expect(api.putStock).toHaveBeenCalledTimes(1);
	expect(onmoved).not.toHaveBeenCalled();
});
