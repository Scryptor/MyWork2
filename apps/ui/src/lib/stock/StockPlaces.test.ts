import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StockItem } from '$api/StockItem';
import { ApiError } from '#lib/api/client.js';
import { clearToken, followStorage, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createStockEditor } from './editor.svelte.js';
import { deletedItem, place, rack, stockItem } from './places.test-helper.js';

const api = vi.hoisted(() => ({
	watchListChanges: vi.fn(),
	stockReturns: vi.fn(),
	postStockOperation: vi.fn(),
	putStock: vi.fn(),
	saveStockBalance: vi.fn(),
	transferStock: vi.fn(),
	moveStock: vi.fn(),
	unplaceStock: vi.fn(),
	getStockItem: vi.fn(),
	updateStockItem: vi.fn(),
	listStock: vi.fn()
}));
const access = vi.hoisted(() => ({ supported: true, cash: true }));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
vi.mock('#lib/app/context.svelte.js', async () => {
	const { POINTS } = await import('#lib/app/fixtures.test-helper.js');
	return {
		app: {
			get activePoints() {
				return this.points.filter((p) => !p.archived);
			},
			points: [...POINTS, { ...POINTS[0], id: 3, name: 'Север' }],
			point: 1,
			get stockOperationsSupported() {
				return access.supported;
			},
			can: (p: string) => !p.startsWith('cash') || access.cash
		}
	};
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
	vi.resetAllMocks();
	api.stockReturns.mockResolvedValue([]);
	api.watchListChanges.mockReturnValue(() => {});
	access.cash = true;
	access.supported = true;
});
afterEach(() => {
	clearToken();
	for (const t of toast.items) toast.dismiss(t.id);
});

async function choose(ui: ReturnType<typeof userEvent.setup>, field: string, name: string) {
	const dialog = within(await screen.findByRole('dialog'));
	dialog.getByRole('combobox', { name: field }).focus();
	await ui.keyboard('{Enter}');
	await ui.click(await screen.findByText(name, { selector: '[role="option"]' }));
}

async function confirm(ui: ReturnType<typeof userEvent.setup>, name = 'Списать') {
	await ui.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
}

describe('StockPlaces', () => {
	it('после конфликта сохраняет партию и сумму закупки', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		const fresh = next(item, { price: 275000 });
		api.postStockOperation
			.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Запись изменена', null))
			.mockResolvedValueOnce(next(fresh, { quantity: 15, unplaced: 15 }));
		api.getStockItem.mockResolvedValueOnce(fresh);
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Без точки/ }));
		await choose(ui, 'Причина', 'Оплаченная закупка');
		const dialog = within(screen.getByRole('dialog'));
		const qty = dialog.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '10');
		const paid = dialog.getByRole('textbox', { name: /Оплачено/ });
		await ui.clear(paid);
		await ui.type(paid, '24000');
		await confirm(ui, 'Записать закупку');
		expect(await dialog.findByRole('alert')).toHaveTextContent(/Позиция изменилась/);
		expect(qty).toHaveValue('10');
		expect(dialog.getByRole('textbox', { name: /Цена за штуку/ })).toHaveValue('2\u202f500');
		expect(paid).toHaveValue('24\u202f000');
		expect(api.postStockOperation).toHaveBeenCalledOnce();
		await confirm(ui, 'Записать закупку');
		expect(api.postStockOperation).toHaveBeenNthCalledWith(
			2,
			7,
			expect.objectContaining({
				version: 2,
				operation: {
					kind: 'purchase',
					lot: { point_id: 0, quantity: 10, unit_price: 250000 },
					payment: { amount: 2400000, method: 'cash' }
				}
			})
		);
	});

	it('после конфликта не списывает больше остатка', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		api.postStockOperation.mockRejectedValueOnce(
			new ApiError(409, 'conflict', 'Запись изменена', null)
		);
		api.getStockItem.mockResolvedValueOnce(next(item, { quantity: 2, unplaced: 2 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		const dialog = within(await screen.findByRole('dialog'));
		const qty = dialog.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '3');
		await confirm(ui);
		expect(await dialog.findByRole('alert')).toHaveTextContent(/Позиция изменилась/);
		expect(qty).toHaveValue('3');
		expect(dialog.getByRole('button', { name: 'Списать' })).toBeDisabled();
		expect(dialog.getByText('На точке недостаточно деталей.')).toBeVisible();
		expect(api.postStockOperation).toHaveBeenCalledOnce();
	});

	it.each([404, 500])('удалённая позиция сообщает карточке, ответ %i', async (status) => {
		const editor = editorOf(stockItem());
		const ongone = vi.fn();
		api.getStockItem.mockRejectedValueOnce(
			new ApiError(status, status === 404 ? 'not_found' : 'internal', 'Позиция недоступна', null)
		);
		render(Harness, { editor, racks, ongone });
		await api.watchListChanges.mock.calls.find(([topic]) => topic === 'stock')?.[1]();
		if (status === 404) {
			expect(ongone).toHaveBeenCalledExactlyOnceWith(editor);
			expect(toast.items).toHaveLength(0);
		} else {
			expect(ongone).not.toHaveBeenCalled();
			expect(toast.items[0]?.message).toContain('Позиция недоступна');
		}
	});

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
		expect(screen.getByRole('group', { name: 'Без точки' })).toHaveTextContent('1 шт.');
		expect(screen.queryByRole('button')).toBeNull();
	});

	it('сначала показывает выбранную точку, число открывает именно её остаток', async () => {
		const ui = userEvent.setup();
		render(Harness, { editor: editorOf(splitItem()), racks, preferredPoint: 3 });
		const section = within(screen.getByRole('region', { name: 'Остатки и хранение' }));
		expect(section.getByText('Всего 8 шт.')).toBeVisible();
		expect(section.getAllByRole('group')[0]).toHaveAccessibleName('Север');
		const count = section.getByRole('button', { name: /Изменить остаток.*Север/ });
		expect(count).toHaveTextContent('2');
		await ui.click(count);
		const dialog = within(await screen.findByRole('dialog', { name: 'Остаток по точке' }));
		expect(dialog.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Север');
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toHaveValue('2');
	});

	it('оставляет выбранную в списке точку первой даже при отсутствии её строки на сервере', () => {
		const ed = editorOf(stockItem({ quantity: 2, unplaced: 2 }));
		render(Harness, { editor: ed, racks, preferredPoint: 3 });
		const rows = screen.getAllByRole('group');
		expect(rows[0]).toHaveAccessibleName('Север');
		expect(rows[1]).toHaveAccessibleName('Без точки');
		expect(screen.getByRole('button', { name: /Изменить остаток.*Север/ })).toHaveTextContent('0');
		expect(screen.getByText('Всего 2 шт.')).toBeVisible();
		expect(ed.item.balances).toEqual([]);
	});

	it('после последней штуки без точки оставляет плюс на том же месте', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ quantity: 1, unplaced: 1 });
		const empty = next(item, { quantity: 0, unplaced: 0 });
		api.saveStockBalance
			.mockResolvedValueOnce(empty)
			.mockResolvedValueOnce({ ...item, version: 3 });
		render(Harness, { editor: editorOf(item), racks });
		const less = () => screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ });
		await ui.click(less());
		await choose(ui, 'Причина', 'Пересчёт');
		await confirm(ui, 'Сохранить остаток');
		expect(await screen.findByText('Всего 0 шт.')).toBeVisible();
		expect(less()).toBeDisabled();
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Без точки/ }));
		await confirm(ui, 'Сохранить остаток');
		expect(await screen.findByText('Всего 1 шт.')).toBeVisible();
		expect(api.saveStockBalance.mock.calls).toEqual([
			[7, { version: 1, service_point_id: 0, quantity: 0, restock_threshold: null }],
			[7, { version: 2, service_point_id: 0, quantity: 1, restock_threshold: null }]
		]);
	});

	it('при уменьшении сохраняет местный порог и дожидается записи примечания', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		const ed = editorOf(item);
		api.updateStockItem.mockResolvedValueOnce(next(item, { note: 'Проверено' }));
		const updated = splitItem();
		updated.balances[0] = { service_point_id: 1, quantity: 4, unplaced: 1, restock_threshold: 6 };
		api.saveStockBalance.mockResolvedValueOnce({
			...updated,
			quantity: 7,
			unplaced: 4,
			version: 3
		});
		render(Harness, { editor: ed, racks });
		ed.autosave.edit('note', 'Проверено');
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Центр/ }));
		await choose(ui, 'Причина', 'Пересчёт');
		await confirm(ui, 'Сохранить остаток');
		expect(await screen.findByText('Всего 7 шт.')).toBeVisible();
		expect(api.saveStockBalance).toHaveBeenCalledWith(7, {
			version: 2,
			service_point_id: 1,
			quantity: 4,
			restock_threshold: 6
		});
		expect(screen.getByRole('group', { name: 'Центр' })).toHaveTextContent('B-2-4 · 3 шт.');
	});

	it('перед уменьшением показывает первую ячейку этой точки, отмена не меняет склад', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		item.places.push({ ...place('C-1', 2), service_point_id: 3 });
		item.balances[1]!.unplaced = 0;
		item.unplaced = 3;
		api.postStockOperation.mockResolvedValueOnce(next(item, { quantity: 7 }));
		render(Harness, { editor: editorOf(item), racks });
		const less = () => screen.getByRole('button', { name: /Уменьшить остаток.*Север/ });
		await ui.click(less());
		const confirmation = await screen.findByRole('dialog', { name: 'Списание' });
		expect(confirmation).toHaveTextContent('C-1');
		expect(confirmation).not.toHaveTextContent('B-2-4');
		await ui.click(within(confirmation).getByRole('button', { name: 'Отмена' }));
		expect(api.saveStockBalance).not.toHaveBeenCalled();
		expect(api.postStockOperation).not.toHaveBeenCalled();
		await ui.click(less());
		await confirm(ui);
		expect(await screen.findByText('Всего 7 шт.')).toBeVisible();
		expect(api.postStockOperation).toHaveBeenCalledWith(7, {
			version: 1,
			request_key: expect.any(String),
			note: '',
			operation: { kind: 'damage', lot: { point_id: 3, quantity: 1, unit_price: item.price } }
		});
	});

	it('не повторяет списание после изменения другим сотрудником', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		api.postStockOperation.mockRejectedValueOnce(
			new ApiError(409, 'conflict', 'Запись изменена', null)
		);
		api.getStockItem.mockResolvedValueOnce(next(item, { quantity: 2, unplaced: 2 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		await confirm(ui);
		expect(await screen.findByRole('alert')).toHaveTextContent(/Позиция изменилась/);
		expect(screen.getByRole('dialog')).toHaveTextContent('2 → 1 шт.');
		expect(api.postStockOperation).toHaveBeenCalledTimes(1);
	});

	it('до подтверждения ячейки сохраняет собственную правку и отправляет свежую версию', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ quantity: 1, places: [place('A-1', 1)], unplaced: 0 });
		const ed = editorOf(item);
		render(Harness, { editor: ed, racks });
		api.updateStockItem.mockResolvedValueOnce(next(item, { note: 'Разъём' }));
		api.postStockOperation.mockResolvedValueOnce({ ...item, quantity: 0, places: [], version: 3 });
		ed.autosave.edit('note', 'Разъём');
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		await confirm(ui);
		await waitFor(() => expect(ed.item.quantity).toBe(0));
		expect(api.postStockOperation).toHaveBeenCalledWith(7, {
			version: 2,
			request_key: expect.any(String),
			note: '',
			operation: { kind: 'damage', lot: { point_id: 0, quantity: 1, unit_price: item.price } }
		});
	});

	it('считает партию и разницу при частичном возмещении, цену карточки не меняет', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		item.price = 0;
		api.postStockOperation.mockResolvedValueOnce(next(item, { quantity: 5 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Центр/ }));
		const modal = await screen.findByRole('dialog', { name: 'Списание' });
		const dialog = within(modal);
		expect(modal).toHaveTextContent(/Стоимость не учтена/);
		expect(api.postStockOperation).not.toHaveBeenCalled();
		await choose(ui, 'Причина', 'Возврат поставщику');
		expect(dialog.queryByRole('textbox', { name: /^Получено/ })).toBeNull();
		await choose(ui, 'Результат', 'Деньги получены');
		const qty = dialog.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '3');
		const price = dialog.getByRole('textbox', { name: 'Цена за штуку' });
		await ui.clear(price);
		await ui.type(price, '500');
		await ui.tab();
		expect(modal).toHaveTextContent('B-2-4 · 1 шт.');
		expect(modal).toHaveTextContent('5 → 2 шт.');
		const paid = dialog.getByRole('textbox', { name: /^Получено/ });
		expect((paid as HTMLInputElement).value.replace(/\s/g, '')).toBe('1500');
		await ui.clear(paid);
		await ui.type(paid, '1200');
		await ui.click(dialog.getByRole('radio', { name: 'Перевод' }));
		await ui.type(dialog.getByRole('textbox', { name: 'Примечание' }), 'Сервис');
		expect(modal).toHaveTextContent(/Потери\s*300 ₽/);
		expect(modal).toHaveTextContent(/Касса\s*\+1 200 ₽/);
		await confirm(ui, 'Вернуть поставщику');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.updateStockItem).not.toHaveBeenCalled();
		expect(api.postStockOperation).toHaveBeenCalledWith(7, {
			version: 1,
			request_key: expect.any(String),
			note: 'Сервис',
			operation: {
				kind: 'supplier_refund',
				lot: { point_id: 1, quantity: 3, unit_price: 50000 },
				payment: { amount: 120000, method: 'transfer' }
			}
		});
	});

	it('обновляет открытый возврат и количество у наблюдателя при правке на другом рабочем месте', async () => {
		const item = stockItem();
		const ed = editorOf(item);
		const stop = vi.fn();
		api.watchListChanges.mockReturnValueOnce(stop);
		api.stockReturns
			.mockResolvedValueOnce([])
			.mockResolvedValueOnce([
				{
					id: 33,
					stock_item_id: item.id,
					item_name: item.display_name,
					point_id: 0,
					point: 'Без точки',
					quantity: 1,
					unit_price: item.price,
					created_at: item.created_at,
					note: 'Проверка платы'
				}
			])
			.mockResolvedValueOnce([]);
		const { unmount } = render(Harness, { editor: ed, racks, canEdit: false });
		expect(api.watchListChanges).toHaveBeenCalledWith('stock', expect.any(Function));
		const refresh = api.watchListChanges.mock.calls[0]![1];
		const returned = next(item, { quantity: 4, unplaced: 4 });
		api.getStockItem.mockResolvedValueOnce(returned).mockResolvedValueOnce(next(returned, {}));
		refresh();
		expect(await screen.findByText(/Проверка платы/)).toBeVisible();
		expect(screen.getByText('Всего 4 шт.')).toBeVisible();
		expect(screen.queryByRole('button', { name: /Закрыть возврат/ })).toBeNull();
		refresh();
		await waitFor(() => expect(screen.queryByText(/Проверка платы/)).toBeNull());
		expect(ed.item.version).toBe(3);
		unmount();
		expect(stop).toHaveBeenCalled();
	});

	it('уведомление не меняет подтверждаемую версию и не стирает черновик', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		const ed = editorOf(item);
		render(Harness, { editor: ed, racks });
		const refresh = api.watchListChanges.mock.calls[0]![1];
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		const revised = next(item, { quantity: 3, unplaced: 3 });
		api.getStockItem.mockResolvedValue(revised);
		refresh();
		await waitFor(() => expect(ed.item.version).toBe(2));
		expect(screen.getByRole('dialog')).toHaveTextContent('5 → 4 шт.');
		api.postStockOperation.mockRejectedValueOnce(
			new ApiError(409, 'conflict', 'Запись изменена', null)
		);
		await confirm(ui);
		await screen.findByRole('alert');
		expect(api.postStockOperation.mock.calls[0]![1].version).toBe(1);
		expect(screen.getByRole('dialog')).toHaveTextContent('3 → 2 шт.');
		ed.autosave.edit('note', 'Своя правка');
		api.getStockItem.mockResolvedValue(next(revised, { note: 'Чужая правка' }));
		await refresh();
		expect(ed.item.version).toBe(2);
		expect(ed.unsaved).toBe(true);
		ed.dispose();
	});

	it('находит открытый возврат, решает его по исходной цене и обновляет список', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ price: 900000 });
		api.stockReturns.mockResolvedValueOnce([
			{
				id: 12,
				stock_item_id: 7,
				item_name: item.display_name,
				point_id: 1,
				point: 'Центр',
				quantity: 1,
				created_at: item.created_at,
				unit_price: 150000,
				note: 'Плата А'
			}
		]);
		api.postStockOperation.mockResolvedValueOnce(next(item, {}));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(await screen.findByRole('button', { name: /Закрыть возврат/ }));
		const modal = await screen.findByRole('dialog');
		expect(modal).toHaveTextContent('Плата А');
		expect(within(modal).queryByRole('textbox', { name: 'Количество' })).toBeNull();
		await choose(ui, 'Результат', 'Без возмещения');
		expect(modal).toHaveTextContent(/Потери\s*1 500 ₽/);
		await confirm(ui, 'Закрыть возврат');
		await waitFor(() => expect(screen.queryByText('Плата А')).toBeNull());
		expect(api.postStockOperation).toHaveBeenCalledWith(7, {
			version: 1,
			request_key: expect.any(String),
			note: '',
			operation: { kind: 'refusal', return_id: 12 }
		});
		expect(api.stockReturns).toHaveBeenCalledTimes(2);
	});

	it.each(['', '0', '8', '1,5', '-2'])(
		'не списывает другое количество вместо «%s» по Ctrl+Enter или после выхода из поля',
		async (raw) => {
			const ui = userEvent.setup();
			const item = stockItem();
			api.postStockOperation.mockResolvedValue(next(item, { quantity: 3, unplaced: 3 }));
			render(Harness, { editor: editorOf(item), racks });
			await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
			await choose(ui, 'Причина', 'Возврат поставщику');
			await choose(ui, 'Результат', 'Деньги получены');
			const form = within(await screen.findByRole('dialog'));
			const qty = form.getByRole('textbox', { name: 'Количество' });
			await ui.clear(qty);
			await ui.type(qty, '4');
			await ui.clear(qty);
			if (raw) await ui.type(qty, raw);
			await ui.keyboard('{Control>}{Enter}{/Control}');
			expect(api.postStockOperation).not.toHaveBeenCalled();
			await ui.tab();
			expect(qty).toHaveValue(raw);
			expect(qty).toHaveAttribute('aria-invalid', 'true');
			expect(form.getByRole('button', { name: 'Вернуть поставщику' })).toBeDisabled();
			await ui.clear(qty);
			await ui.type(qty, '2');
			await ui.keyboard('{Control>}{Enter}{/Control}');
			await waitFor(() => expect(api.postStockOperation).toHaveBeenCalledTimes(1));
			expect(api.postStockOperation.mock.calls[0]![1].operation).toMatchObject({
				lot: { quantity: 2 },
				payment: { amount: 500000 }
			});
		}
	);

	it('не проводит оплаченную закупку с пустым количеством по горячей клавише', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		api.postStockOperation.mockResolvedValue(next(item, {}));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Без точки/ }));
		await choose(ui, 'Причина', 'Оплаченная закупка');
		const form = within(await screen.findByRole('dialog'));
		await ui.clear(form.getByRole('textbox', { name: 'Количество' }));
		await ui.keyboard('{Meta>}{Enter}{/Meta}');
		expect(api.postStockOperation).not.toHaveBeenCalled();
		expect(form.getByRole('button', { name: 'Записать закупку' })).toBeDisabled();
	});

	it('в точной правке пустое поле не обнуляет остаток, явный ноль можно сохранить', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		api.saveStockBalance.mockResolvedValue(next(item, { quantity: 0, unplaced: 0 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Изменить остаток.*Без точки/ }));
		const form = within(await screen.findByRole('dialog'));
		const qty = form.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(api.saveStockBalance).not.toHaveBeenCalled();
		await ui.tab();
		expect(qty).toHaveValue('');
		await ui.type(qty, '0');
		await ui.keyboard('{Control>}{Enter}{/Control}');
		await waitFor(() => expect(api.saveStockBalance).toHaveBeenCalledTimes(1));
		expect(api.saveStockBalance.mock.calls[0]![1].quantity).toBe(0);
	});

	it('проверяет собственный порог точки и принимает число с разрядами из буфера', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		api.saveStockBalance.mockResolvedValue(next(item, {}));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Изменить остаток.*Центр/ }));
		const form = within(await screen.findByRole('dialog'));
		const threshold = form.getByRole('textbox', { name: 'Докупить при' });
		await ui.clear(threshold);
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(api.saveStockBalance).not.toHaveBeenCalled();
		await ui.paste('1 234');
		await ui.keyboard('{Control>}{Enter}{/Control}');
		await waitFor(() => expect(api.saveStockBalance).toHaveBeenCalledTimes(1));
		expect(api.saveStockBalance.mock.calls[0]![1].restock_threshold).toBe(1234);
	});

	it('не перемещает больше доступного и сбрасывает ошибку при смене точки', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		api.transferStock.mockResolvedValue(next(item, {}));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: 'Переместить' }));
		const form = within(await screen.findByRole('dialog'));
		await choose(ui, 'Куда', 'Точка не указана');
		const qty = form.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '12');
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(api.transferStock).not.toHaveBeenCalled();
		await choose(ui, 'Откуда', 'Север · 2 шт.');
		expect(qty).toHaveValue('1');
		expect(form.getByRole('button', { name: 'Переместить' })).toBeEnabled();
	});

	it('после повторного входа того же сотрудника не теряет ответ или ключ повтора', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		setToken('first-tab', true, 42);
		const rotate = (token: string) => {
			localStorage.setItem('mw.session', JSON.stringify({ token, user_id: 42 }));
			expect(followStorage()).toBe(false);
		};
		const first = Promise.withResolvers<StockItem>();
		api.postStockOperation
			.mockReturnValueOnce(first.promise)
			.mockResolvedValueOnce(next(item, { quantity: 6 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Без точки/ }));
		await choose(ui, 'Причина', 'Оплаченная закупка');
		rotate('second-tab');
		await confirm(ui, 'Записать закупку');
		expect(api.postStockOperation).toHaveBeenCalledTimes(1);
		rotate('third-tab');
		first.reject(new Error('Нет ответа'));
		await screen.findByRole('button', { name: 'Повторить' });
		rotate('fourth-tab');
		await confirm(ui, 'Повторить');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.postStockOperation).toHaveBeenCalledTimes(2);
		expect(api.postStockOperation.mock.calls[1]).toEqual(api.postStockOperation.mock.calls[0]);
	});

	it('показывает успешный результат, если сеанс того же сотрудника обновился во время запроса', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		setToken('first-tab', true, 42);
		const first = Promise.withResolvers<StockItem>();
		api.postStockOperation.mockReturnValueOnce(first.promise);
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		await confirm(ui);
		expect(api.postStockOperation).toHaveBeenCalledTimes(1);
		setToken('second-tab', true, 42);
		first.resolve(next(item, { quantity: 4 }));
		await screen.findByText('Всего 4 шт.');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	});

	it.each(['changed', 'reset'])('не передаёт операцию в другой сеанс (%s)', async (mode) => {
		const ui = userEvent.setup();
		setToken('first-tab', true, 42);
		render(Harness, { editor: editorOf(stockItem()), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		if (mode === 'reset') resetSession();
		setToken('second-tab', true, mode === 'reset' ? 42 : 43);
		await confirm(ui);
		expect(api.postStockOperation).not.toHaveBeenCalled();
	});

	it('повтор после потери ответа проводит одну и ту же закупку', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		api.postStockOperation
			.mockRejectedValueOnce(new Error('обрыв'))
			.mockResolvedValueOnce(next(item, { quantity: 6, unplaced: 6 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Без точки/ }));
		await choose(ui, 'Точка', 'Центр');
		await choose(ui, 'Причина', 'Оплаченная закупка');
		const modal = await screen.findByRole('dialog');
		expect(modal).toHaveTextContent(/Касса\s*−2 500 ₽/);
		const pay = within(modal).getByRole('textbox', { name: /^Оплачено/ });
		await ui.clear(pay);
		await ui.type(pay, '3,456');
		expect(within(modal).getByRole('button', { name: 'Записать закупку' })).toBeDisabled();
		await ui.clear(pay);
		await ui.type(pay, '2500,15');
		await confirm(ui, 'Записать закупку');
		await waitFor(() => expect(pay).toBeDisabled());
		await confirm(ui, 'Повторить');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		const calls = api.postStockOperation.mock.calls;
		expect(calls).toHaveLength(2);
		expect(calls[0]).toEqual([
			7,
			{
				version: 1,
				request_key: expect.any(String),
				note: '',
				operation: {
					kind: 'purchase',
					lot: { point_id: 1, quantity: 1, unit_price: 250000 },
					payment: { amount: 250015, method: 'cash' }
				}
			}
		]);
		expect(calls[1]).toEqual(calls[0]);
	});

	it('без кассовых прав разрешает передать брак, но не принять деньги', async () => {
		const ui = userEvent.setup();
		access.cash = false;
		const item = stockItem();
		api.postStockOperation.mockResolvedValueOnce(next(item, { quantity: 4, unplaced: 4 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		await choose(ui, 'Причина', 'Возврат поставщику');
		const modal = await screen.findByRole('dialog');
		expect(within(modal).queryByRole('combobox', { name: 'Результат' })).toBeNull();
		expect(modal).toHaveTextContent(/Ждём деньги или замену/);
		expect(within(modal).queryByRole('textbox', { name: /^Получено/ })).toBeNull();
		await confirm(ui, 'Вернуть поставщику');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.postStockOperation).toHaveBeenCalledWith(7, {
			version: 1,
			request_key: expect.any(String),
			note: '',
			operation: { kind: 'supplier_return', lot: { point_id: 0, quantity: 1, unit_price: 250000 } }
		});
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Без точки/ }));
		const plus = within(await screen.findByRole('dialog'));
		expect(plus.queryByRole('combobox', { name: 'Причина' })).toBeNull();
		expect(plus.queryByRole('textbox', { name: /^Оплачено/ })).toBeNull();
	});

	it('на старом сервере предлагает только пересчёт и объясняет, как подключить операции', async () => {
		const ui = userEvent.setup();
		access.supported = false;
		render(Harness, { editor: editorOf(stockItem()), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		const modal = await screen.findByRole('dialog');
		expect(modal).toHaveTextContent('Обновите сервер');
		expect(within(modal).queryByRole('combobox', { name: 'Причина' })).toBeNull();
		expect(api.stockReturns).not.toHaveBeenCalled();
		expect(within(modal).getByRole('button', { name: 'Сохранить остаток' })).toBeEnabled();
	});

	it('не подменяет назначение свободных деталей переносом из ячейки после конфликта', async () => {
		const ui = userEvent.setup();
		const item = splitItem();
		const ed = editorOf(item);
		api.transferStock.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Запись изменена', null));
		api.getStockItem.mockResolvedValueOnce(
			next(item, {
				unplaced: 4,
				places: [...item.places, place('K-2', 1)],
				balances: item.balances.map((r) =>
					r.service_point_id === null ? { ...r, unplaced: 0 } : r
				)
			})
		);
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: 'Указать точку' }));
		const dialog = within(await screen.findByRole('dialog'));
		dialog.getByRole('combobox', { name: 'Куда' }).focus();
		await ui.keyboard('{Enter}');
		await ui.click(await screen.findByText('Север', { selector: '[role="option"]' }));
		const save = dialog.getByRole('button', { name: 'Указать точку' });
		await ui.click(save);
		expect(await dialog.findByRole('alert')).toHaveTextContent(/Позиция изменилась/);
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toBeDisabled();
		expect(save).toBeDisabled();
		expect(api.transferStock).toHaveBeenCalledTimes(1);
	});

	it('назначает точку только свободному остатку, не забирая детали из шкафа', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ places: [place('A-1', 3)], unplaced: 2 });
		api.transferStock.mockResolvedValueOnce(
			next(item, {
				balances: [
					{ service_point_id: 1, quantity: 2, unplaced: 2, restock_threshold: null },
					{ service_point_id: null, quantity: 3, unplaced: 0, restock_threshold: null }
				]
			})
		);
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: 'Указать точку' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Указать точку хранения' }));
		expect(dialog.queryByRole('combobox', { name: 'Откуда' })).toBeNull();
		const n = dialog.getByRole('textbox', { name: 'Количество' });
		expect(n).toHaveValue('2');
		await ui.clear(n);
		await ui.type(n, '5');
		dialog.getByRole('combobox', { name: 'Куда' }).focus();
		await ui.keyboard('{Enter}');
		await ui.click(await screen.findByText('Центр', { selector: '[role="option"]' }));
		const assign = dialog.getByRole('button', { name: 'Указать точку' });
		expect(n).toHaveValue('5');
		expect(n).toHaveAttribute('aria-invalid', 'true');
		expect(assign).toBeDisabled();
		await ui.clear(n);
		await ui.type(n, '2');
		await ui.click(assign);
		await waitFor(() =>
			expect(api.transferStock).toHaveBeenCalledWith(7, {
				version: 1,
				from: 0,
				to: 1,
				quantity: 2
			})
		);
		expect(screen.getByText('Всего 5 шт.')).toBeVisible();
		expect(screen.getByRole('group', { name: 'Без точки' })).toHaveTextContent('A-1 · 3 шт.');
	});

	it('при запасе только в архиве оставляет действующую точку для закупки', async () => {
		const ui = userEvent.setup();
		const item = stockItem({
			quantity: 2,
			unplaced: 2,
			balances: [{ service_point_id: 2, quantity: 2, unplaced: 2, restock_threshold: null }]
		});
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Увеличить остаток.*Центр/ }));
		const form = within(await screen.findByRole('dialog', { name: 'Поступление' }));
		expect(form.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Центр');
	});

	it('при правке количества сохраняет фактическую сумму всей партии, а ноль поясняет', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ price: 0 });
		api.postStockOperation.mockResolvedValue(next(item, { quantity: 3, unplaced: 3 }));
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /Уменьшить остаток.*Без точки/ }));
		await choose(ui, 'Причина', 'Возврат поставщику');
		await choose(ui, 'Результат', 'Деньги получены');
		const modal = await screen.findByRole('dialog');
		const form = within(modal);
		expect(form.getByRole('button', { name: 'Вернуть поставщику' })).toBeDisabled();
		expect(modal).toHaveTextContent('Укажите сумму больше нуля');
		const paid = form.getByRole('textbox', { name: /Получено/ });
		await ui.clear(paid);
		await ui.type(paid, '1200');
		const price = form.getByRole('textbox', { name: 'Цена за штуку' });
		await ui.clear(price);
		await ui.type(price, '750');
		const qty = form.getByRole('textbox', { name: 'Количество' });
		await ui.clear(qty);
		await ui.type(qty, '2');
		await ui.tab();
		expect(modal).toHaveTextContent(/Потери\s*300 ₽/);
		await confirm(ui, 'Вернуть поставщику');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.postStockOperation.mock.calls[0]![1].operation).toEqual({
			kind: 'supplier_refund',
			lot: { point_id: 0, quantity: 2, unit_price: 75000 },
			payment: { amount: 120000, method: 'cash' }
		});
	});

	it('не предлагает пополнить архив и ограничивает плюс общим максимумом', () => {
		const item = stockItem({
			quantity: 1_000_000,
			unplaced: 1_000_000,
			balances: [
				{ service_point_id: 1, quantity: 900_000, unplaced: 900_000, restock_threshold: null },
				{ service_point_id: 2, quantity: 100_000, unplaced: 100_000, restock_threshold: null }
			]
		});
		render(Harness, { editor: editorOf(item), racks });
		expect(screen.getByRole('button', { name: /Увеличить остаток.*Центр/ })).toBeDisabled();
		expect(screen.queryByRole('button', { name: /Увеличить остаток.*Склад/ })).toBeNull();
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
			version: item.version,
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
		expect(screen.getByRole('button', { name: /Увеличить остаток.*Центр/ })).toBeEnabled();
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
		expect(group.getByRole('button', { name: /Уменьшить остаток/ })).toBeDisabled();
		await ui.click(group.getByRole('button', { name: /Изменить остаток/ }));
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
		expect(dialog.getByText(/из ячеек/)).toHaveTextContent('B-2-4 · 2 шт.');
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

	it('после конфликта не повторяет раскладку с новой версией', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ version: 7 });
		const ed = editorOf(item);
		api.putStock.mockRejectedValue(new ApiError(409, 'conflict', 'Конфликт', null));
		api.getStockItem.mockResolvedValue(next(item, { unplaced: 3, places: [place('B-2-4', 2)] }));
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: /^Положить…/ }));
		const dialog = within(await screen.findByRole('dialog'));
		await ui.type(dialog.getByRole('combobox', { name: 'Ячейка' }), 'B-2-4');
		await ui.click(await option());
		await ui.click(dialog.getByRole('button', { name: 'Положить' }));
		expect(await dialog.findByText(/Позиция изменилась/)).toBeVisible();
		expect(api.putStock).toHaveBeenCalledTimes(1);
		expect(api.putStock).toHaveBeenCalledWith(7, expect.objectContaining({ version: 7 }));
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toHaveValue('3');
	});

	it('если остаток уменьшился при открытом окне, показывает доступное количество до записи', async () => {
		const ui = userEvent.setup();
		const item = stockItem();
		const ed = editorOf(item);
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: /^Положить…/ }));
		const dialog = within(await screen.findByRole('dialog'));
		await ui.type(dialog.getByRole('combobox', { name: 'Ячейка' }), 'B-2-4');
		await ui.click(await option());
		ed.receive(next(item, { quantity: 3, unplaced: 3 }));
		await ui.click(dialog.getByRole('button', { name: 'Положить' }));
		expect(await dialog.findByText('Столько нет — не разложено 3 шт.')).toBeVisible();
		expect(api.putStock).not.toHaveBeenCalled();
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toHaveValue('3');
	});

	it('при перемещении сверяет остаток в исходной ячейке с текущей позицией', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ places: [place('B-2-4', 5)], unplaced: 0 });
		const ed = editorOf(item);
		render(Harness, { editor: ed, racks });
		await ui.click(screen.getByRole('button', { name: /^Переложить…/ }));
		const dialog = within(await screen.findByRole('dialog'));
		await ui.type(dialog.getByRole('combobox', { name: 'Ячейка' }), 'A-1');
		await ui.click(await option());
		ed.receive(next(item, { quantity: 2, places: [place('B-2-4', 2)] }));
		await ui.click(dialog.getByRole('button', { name: 'Переложить' }));
		expect(api.moveStock).not.toHaveBeenCalled();
		expect(await dialog.findByText(/Столько нет.*2 шт/)).toBeVisible();
		expect(dialog.getByRole('textbox', { name: 'Количество' })).toHaveValue('2');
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
			version: item.version + 1,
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

	it('при снятии с ячейки объясняет, что позицию удалили', async () => {
		const ui = userEvent.setup();
		const item = stockItem({ quantity: 3, places: [place('B-2-4', 3)], unplaced: 0 });
		api.unplaceStock.mockRejectedValue(deletedItem());
		render(Harness, { editor: editorOf(item), racks });
		await ui.click(screen.getByRole('button', { name: /^Убрать из ячейки/ }));
		await waitFor(() => expect(toast.items[0]?.message).toContain('Запись удалена'));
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
			version: item.version,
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
