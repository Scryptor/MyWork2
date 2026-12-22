import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StockEntryCommand } from '$api/StockEntryCommand';
import { ApiError } from '#lib/api/client.js';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { createEntryWrite } from './entry-write.svelte.js';

const api = vi.hoisted(() => ({ createStockEntry: vi.fn(), createStockItem: vi.fn() }));
const context = vi.hoisted(() => ({
	stockCatalogSupported: true,
	stockEntryPurchaseSupported: true
}));
vi.mock('#lib/api/stock-catalog.js', () => api);
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/app/context.svelte.js', () => ({ app: context }));

function draft(): Omit<StockEntryCommand, 'request_key'> {
	return {
		item: {
			name: 'Модуль',
			category_id: null,
			model: 'A52',
			price: 220000,
			quantity: 7,
			brand: 'Кит',
			color: 'Чёрный',
			part_type: '',
			device_type: '',
			note: '',
			restock_threshold: 2,
			compatibility: [{ brand: 'Кит', model: 'A53' }],
			service_point_id: 4,
			place: { rack_id: 9, shelf: 1, cell: 2 }
		},
		offer: { id: 5, version: 2 },
		acknowledged_import_id: 17
	};
}

beforeEach(() => {
	vi.resetAllMocks();
	context.stockCatalogSupported = true;
	context.stockEntryPurchaseSupported = true;
	setToken('session-1', true, 1);
});
afterEach(() => clearToken());

describe('createEntryWrite', () => {
	it('двойная отправка и повтор во время работы сохраняют только первую позицию', async () => {
		let finish!: (v: { id: number }) => void;
		api.createStockEntry.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
		const write = createEntryWrite();
		const first = write.submit(draft(), true);
		expect(write.busy).toBe(true);
		expect(await write.submit(draft(), false)).toBeUndefined();
		expect(await write.retry()).toBeUndefined();
		finish({ id: 19 });
		expect(await first).toMatchObject({ result: { id: 19 }, again: true });
		expect(write.busy).toBe(false);
		expect(write.uncertain).toBe(false);
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
	});

	it('после обрыва блокирует новый ввод, повторяет исходную команду и решение о серии с тем же ключом', async () => {
		const interrupted = new Error('Связь прервалась');
		api.createStockEntry
			.mockRejectedValueOnce(interrupted)
			.mockResolvedValueOnce({ id: 20 })
			.mockResolvedValueOnce({ id: 21 });
		const write = createEntryWrite();
		const cmd = draft();
		await expect(write.submit(cmd, true)).rejects.toBe(interrupted);
		expect(write.busy).toBe(false);
		expect(write.uncertain).toBe(true);
		const original = structuredClone(api.createStockEntry.mock.calls[0]![0]);
		expect(original).toEqual({ ...draft(), request_key: expect.any(String) });
		cmd.item.color = 'Синий';
		cmd.item.compatibility[0]!.model = 'A54';
		cmd.item.place!.cell = 3;
		cmd.offer!.id = 6;
		expect(await write.submit(cmd, false)).toBeUndefined();
		expect(api.createStockEntry).toHaveBeenCalledTimes(1);
		// В соседней вкладке тот же сотрудник вошёл снова.
		localStorage.setItem('mw.session', JSON.stringify({ token: 'session-2', user_id: 1 }));
		expect(await write.retry()).toEqual({ result: { id: 20 }, again: true, item: draft().item });
		expect(api.createStockEntry.mock.calls[1]![0]).toEqual(original);
		expect(write.uncertain).toBe(false);
		await write.submit({ item: cmd.item }, false);
		const following = api.createStockEntry.mock.calls[2]![0];
		expect(following).toEqual({ item: cmd.item, request_key: expect.any(String) });
		expect(following.request_key).not.toBe(original.request_key);
	});

	it.each(['другой сотрудник', 'новый сеанс', 'закрытие'])(
		'повтор не уходит после смены контекста (%s)',
		async (reason) => {
			api.createStockEntry.mockRejectedValueOnce(new ApiError(503, 'unavailable', 'Сбой', null));
			const write = createEntryWrite();
			await expect(write.submit(draft(), false)).rejects.toThrow('Сбой');
			if (reason === 'новый сеанс') resetSession();
			else if (reason === 'закрытие') write.dispose();
			else localStorage.setItem('mw.session', JSON.stringify({ token: 'other', user_id: 3 }));
			expect(await write.retry()).toBeUndefined();
			expect(write.uncertain).toBe(false);
			expect(api.createStockEntry).toHaveBeenCalledTimes(1);
		}
	);

	it('не принимает запоздалый результат после закрытия формы', async () => {
		api.createStockEntry.mockResolvedValueOnce({ id: 23 });
		const write = createEntryWrite();
		const pending = write.submit(draft(), true);
		write.dispose();
		expect(await pending).toBeUndefined();
	});

	it('разрешает исправить однозначный отказ и не повторяет команду ошибки', async () => {
		const error = new ApiError(422, 'validation', 'Исправьте цену', null);
		api.createStockEntry.mockRejectedValueOnce(error).mockResolvedValueOnce({ id: 22 });
		const write = createEntryWrite();
		await expect(write.submit(draft(), true)).rejects.toBe(error);
		expect(write.uncertain).toBe(false);
		expect(await write.retry()).toBeUndefined();
		const cmd = draft();
		cmd.item.price = 0;
		expect(await write.submit(cmd, false)).toMatchObject({ result: { id: 22 }, again: false });
		expect(api.createStockEntry.mock.calls[1]![0].item.price).toBe(0);
	});
});

it('отказ в правах на повторе не позволяет отправить новый запрос взамен неподтверждённого', async () => {
	const write = createEntryWrite();
	api.createStockEntry
		.mockRejectedValueOnce(new Error('Связь прервалась'))
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права', null))
		.mockResolvedValueOnce({ id: 18 });
	await expect(write.submit(draft(), false)).rejects.toThrow('Связь прервалась');
	await expect(write.retry()).rejects.toThrow('Нет права');
	expect(write.uncertain).toBe(true);
	expect(await write.submit(draft(), true)).toBeUndefined();
	expect(await write.retry()).toMatchObject({ result: { id: 18 }, again: false });
	expect(api.createStockEntry.mock.calls[2]![0]).toEqual(api.createStockEntry.mock.calls[0]![0]);
});

it('при обрыве повторяет точную сумму и прежний ключ закупки', async () => {
	const write = createEntryWrite();
	const cmd = draft();
	cmd.purchase = { payment: { amount: 152000, method: 'transfer' }, note: 'Курьер' };
	api.createStockEntry
		.mockRejectedValueOnce(new Error('Связь прервалась'))
		.mockResolvedValueOnce({ id: 88 });
	await expect(write.submit(cmd, false)).rejects.toThrow();
	const sent = structuredClone(api.createStockEntry.mock.calls[0]![0]);
	cmd.purchase.payment.amount = 550;
	await write.retry();
	expect(api.createStockEntry.mock.calls[1]![0]).toEqual(sent);
});

it('при отсутствии поддержки не создаёт неоплаченную карточку вместо закупки', async () => {
	context.stockCatalogSupported = false;
	context.stockEntryPurchaseSupported = false;
	const write = createEntryWrite();
	const cmd = draft();
	cmd.purchase = { payment: { amount: 1500, method: 'cash' }, note: '' };
	await expect(write.submit(cmd, false)).rejects.toThrow(/Обновите сервер/);
	expect(write.uncertain).toBe(false);
	expect(api.createStockItem).not.toHaveBeenCalled();
	expect(api.createStockEntry).not.toHaveBeenCalled();
});
