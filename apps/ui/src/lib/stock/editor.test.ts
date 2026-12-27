// @vitest-environment node
import type { StockItem } from '$api/StockItem';
import type { StockItemPatch } from '$api/StockItemPatch';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { normalizeSearch } from '#lib/format/search.js';
import { sameValue } from '#lib/orders/merge.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createStockEditor, type StockEditorApi } from './editor.svelte.js';
import { deletedItem } from './places.test-helper.js';

const conflict = () =>
	new ApiError(409, 'conflict', 'Запись изменена', {
		code: 'conflict',
		message: 'Запись изменена',
		fields: [],
		current_version: 0,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

function item(over: Partial<StockItem> = {}): StockItem {
	return {
		id: 7,
		category_id: null,
		name: '',
		display_name: 'Дисплей iPhone',
		device_type: 'Телефон',
		part_type: 'Дисплей',
		brand: 'Apple',
		model: 'iPhone 12',
		color: '',
		note: '',
		quantity: 5,
		price: 250000,
		restock_threshold: 2,
		compatibility: [],
		needs_restock: false,
		created_at: '2026-11-24T10:00:00',
		updated_at: '2026-11-24T10:00:00',
		version: 1,
		places: [],
		balances: [],
		unplaced: 5,
		...over
	};
}

/** A server of one position: writes check the version like mw-server does. */
function fakeServer(start: StockItem) {
	let current = start;
	const api = {
		getStockItem: vi.fn(async () => current),
		updateStockItem: vi.fn(async (_id: number, version: number, patch: StockItemPatch) => {
			await Promise.resolve();
			const next = { ...current, ...patch };
			// Ядро убирает совпадение с основной парой даже при PATCH без списка.
			next.brand = next.brand.trim();
			next.model = next.model.trim();
			next.note = next.note.trim();
			next.compatibility = next.compatibility.filter(
				(d) =>
					normalizeSearch(d.brand) !== normalizeSearch(next.brand) ||
					normalizeSearch(d.model) !== normalizeSearch(next.model)
			);
			if (sameValue(current, next)) return current;
			if (version !== current.version) throw conflict();
			current = { ...next, version: current.version + 1 };
			return current;
		})
	} satisfies StockEditorApi;
	return {
		api,
		/** Someone writes a part off at another computer. */
		elsewhere(patch: Partial<StockItem>) {
			current = { ...current, ...patch, version: current.version + 1 };
		},
		get current() {
			return current;
		}
	};
}

const settle = async () => {
	for (let i = 0; i < 20; i++) await Promise.resolve();
};

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.useRealTimers();
	for (const t of toast.items) toast.dismiss(t.id);
});

describe('Автосохранение основной пары', () => {
	const a5 = { brand: 'Samsung', model: 'A5' };
	const a4 = { brand: 'Samsung', model: 'A4' };
	const honor = { brand: 'Honor', model: 'A52' };
	const compatibility = [a4, a5, honor];
	const initial = () => item({ brand: 'Samsung', model: 'A52', compatibility });

	it.each([
		{ field: 'model', value: 'a5 ', brand: 'Samsung', remaining: [a4, honor] },
		{ field: 'brand', value: 'Honor', brand: 'Honor', remaining: [a4, a5] }
	] as const)(
		'возвращает пару на прежнее место после паузы в поле $field',
		async ({ field, value, brand, remaining }) => {
			const server = fakeServer(initial());
			const ed = createStockEditor(server.current, { api: server.api });
			if (field === 'brand') ed.autosave.commit(field, value);
			else ed.autosave.edit(field, value);
			await vi.advanceTimersByTimeAsync(600);
			expect(server.current.compatibility).toEqual(remaining);
			expect(server.api.updateStockItem).toHaveBeenCalledWith(7, 1, { [field]: value });
			ed.autosave.release();
			ed.autosave.commit('color', 'Синий');
			await ed.flush();
			expect(server.api.updateStockItem).toHaveBeenLastCalledWith(7, 2, { color: 'Синий' });
			ed.autosave.edit('model', 'A53');
			await expect(ed.flush()).resolves.toBe(true);
			ed.dispose();
			expect(await server.api.getStockItem()).toMatchObject({ brand, model: 'A53', compatibility });
			expect(server.api.updateStockItem).toHaveBeenCalledTimes(3);
			expect(server.api.updateStockItem).toHaveBeenLastCalledWith(7, 3, {
				model: 'A53',
				compatibility
			});
		}
	);

	it.each([
		{ field: 'note', value: ' ', remotePair: a5 },
		{ field: 'model', value: 'A4', remotePair: { brand: 'Honor', model: 'A4' } }
	] as const)(
		'после устаревшей правки $field оставляет чужую пару удалённой',
		async ({ field, value, remotePair }) => {
			const server = fakeServer(
				item({ brand: 'Samsung', model: 'A52', compatibility: [remotePair] })
			);
			const ed = createStockEditor(server.current, { api: server.api });
			await server.api.updateStockItem(7, 1, remotePair);

			ed.autosave.edit(field, value);
			await expect(ed.flush()).resolves.toBe(true);
			expect(ed.item).toMatchObject({ ...remotePair, version: 2, compatibility: [] });
			expect(server.api.getStockItem).not.toHaveBeenCalled();

			ed.autosave.edit('model', 'A53');
			await expect(ed.flush()).resolves.toBe(true);
			expect(server.current).toMatchObject({
				brand: remotePair.brand,
				model: 'A53',
				compatibility: []
			});
			ed.dispose();
		}
	);

	it('учитывает ввод во время сохранения и несколько совпадений подряд', async () => {
		const server = fakeServer(initial());
		const ed = createStockEditor(server.current, { api: server.api });
		ed.autosave.commit('model', 'A5');
		ed.autosave.edit('model', 'A4');
		await ed.flush();
		expect(server.current.compatibility).toEqual([a5, honor]);
		ed.autosave.edit('model', 'A43');
		await ed.flush();
		expect(server.current.compatibility).toEqual(compatibility);
		ed.dispose();
	});

	it('оставляет окончательное совпадение только основной парой и не переносит его в новую карточку', async () => {
		const server = fakeServer(initial());
		const ed = createStockEditor(server.current, { api: server.api });
		ed.autosave.edit('model', 'A5');
		await ed.flush();
		ed.dispose();
		const reopened = createStockEditor(await server.api.getStockItem(), { api: server.api });
		expect(reopened.item.compatibility).toEqual([a4, honor]);
		reopened.autosave.edit('model', 'A53');
		await reopened.flush();
		expect(server.current.compatibility).toEqual([a4, honor]);
		reopened.dispose();
	});

	it('не возвращает явно удалённые пары или заменённый список', async () => {
		const server = fakeServer(initial());
		const ed = createStockEditor(server.current, { api: server.api });
		ed.autosave.commit('compatibility', [a4, honor]);
		ed.autosave.commit('model', 'A5');
		await ed.flush();
		ed.autosave.commit('model', 'A53');
		await ed.flush();
		expect(server.current.compatibility).toEqual([a4, honor]);
		ed.autosave.commit('model', 'A4');
		await ed.flush();
		ed.autosave.commit('compatibility', []);
		ed.autosave.commit('model', 'A43');
		await ed.flush();
		expect(server.current.compatibility).toEqual([]);
		ed.dispose();
	});

	it('спрашивает о конфликте при возврате пары и не затирает чужой список', async () => {
		const server = fakeServer(initial());
		const ed = createStockEditor(server.current, { api: server.api });
		ed.autosave.edit('model', 'A5');
		await ed.flush();
		server.elsewhere({ compatibility: [honor] });
		ed.autosave.edit('model', 'A53');
		await expect(ed.flush()).resolves.toBe(false);
		expect(ed.conflicts.get('compatibility')).toEqual({ mine: compatibility, theirs: [honor] });
		ed.take('compatibility');
		await ed.flush();
		expect(server.current).toMatchObject({ model: 'A53', compatibility: [honor] });
		ed.dispose();
	});

	it('принимает новый список при обновлении карточки до следующей правки', async () => {
		const server = fakeServer(initial());
		const ed = createStockEditor(server.current, { api: server.api });
		ed.autosave.edit('model', 'A5');
		await ed.flush();
		server.elsewhere({ compatibility: [honor] });
		ed.receive(server.current);
		ed.autosave.edit('model', 'A53');
		await ed.flush();
		expect(server.api.updateStockItem).toHaveBeenLastCalledWith(7, 3, { model: 'A53' });
		expect(server.current.compatibility).toEqual([honor]);
		ed.dispose();
	});

	it('после обновления не передаёт чужой список при новом совпадении', async () => {
		const server = fakeServer(initial());
		const ed = createStockEditor(server.current, { api: server.api });
		ed.autosave.edit('model', 'A5');
		await ed.flush();
		server.elsewhere({ compatibility: [a4] });
		ed.receive(server.current);
		ed.autosave.edit('model', 'A4');
		await ed.flush();
		expect(server.api.updateStockItem).toHaveBeenLastCalledWith(7, 3, { model: 'A4' });
		ed.dispose();
	});
});

describe('createStockEditor', () => {
	it('не сбрасывает чужую правку категории до явного выбора и передаёт null при снятии', async () => {
		const server = fakeServer(item({ category_id: 4 }));
		const ed = createStockEditor(server.current, { api: server.api });
		server.elsewhere({ category_id: 9 });
		ed.autosave.commit('category_id', null);
		await expect(ed.flush()).resolves.toBe(false);
		expect(ed.conflicts.get('category_id')).toEqual({ mine: null, theirs: 9 });
		expect(server.current.category_id).toBe(9);
		ed.keep('category_id');
		await ed.flush();
		expect(server.api.updateStockItem).toHaveBeenLastCalledWith(7, 2, { category_id: null });
		expect(server.current.category_id).toBeNull();
		ed.dispose();
	});

	it('saves the price 600 ms after the last key, as one PATCH with the current version', async () => {
		const server = fakeServer(item());
		const emit = vi.fn();
		const ed = createStockEditor(server.current, { api: server.api, emit });
		ed.autosave.edit('price', 300000);
		vi.advanceTimersByTime(599);
		expect(server.api.updateStockItem).not.toHaveBeenCalled();
		ed.autosave.edit('price', 300100);
		vi.advanceTimersByTime(599);
		expect(server.api.updateStockItem).not.toHaveBeenCalled();
		vi.advanceTimersByTime(1);
		await settle();
		expect(server.api.updateStockItem).toHaveBeenCalledTimes(1);
		expect(server.api.updateStockItem).toHaveBeenCalledWith(7, 1, { price: 300100 });
		expect(ed.item.version).toBe(2);
		expect(ed.item.price).toBe(300100);
		expect(emit).toHaveBeenCalledWith(ed.item);
		ed.dispose();
	});

	it('a stale quantity edit after a write-off is a conflict, not an overwrite', async () => {
		const server = fakeServer(item({ quantity: 5 }));
		const ed = createStockEditor(server.current, { api: server.api });
		// Another master wrote one off: 4 left, version 2.
		server.elsewhere({ quantity: 4 });
		ed.autosave.commit('quantity', 9);
		await expect(ed.autosave.flush()).rejects.toMatchObject({ code: 'conflict' });
		await settle();

		expect([...ed.conflicts.keys()]).toEqual(['quantity']);
		expect(ed.conflicts.get('quantity')).toEqual({ mine: 9, theirs: 4 });
		expect(ed.saveState).toBe('conflict');
		// The write-off was not overwritten.
		expect(server.current.quantity).toBe(4);

		ed.take('quantity');
		await settle();
		expect(ed.conflicts.size).toBe(0);
		expect(ed.item.quantity).toBe(4);
		expect(ed.autosave.value('quantity', ed.item.quantity)).toBe(4);
		expect(server.current.quantity).toBe(4);
		ed.dispose();
	});

	it('«Оставить моё» sends own quantity over the newer version', async () => {
		const server = fakeServer(item({ quantity: 5 }));
		const ed = createStockEditor(server.current, { api: server.api });
		server.elsewhere({ quantity: 4 });
		ed.autosave.commit('quantity', 9);
		await expect(ed.autosave.flush()).rejects.toMatchObject({ code: 'conflict' });
		await settle();
		ed.keep('quantity');
		await settle();
		expect(server.current.quantity).toBe(9);
		expect(ed.conflicts.size).toBe(0);
		ed.dispose();
	});

	it('a field changed only elsewhere is taken without a question', async () => {
		const server = fakeServer(item());
		const ed = createStockEditor(server.current, { api: server.api });
		server.elsewhere({ note: 'Заказать у поставщика' });
		ed.autosave.commit('price', 260000);
		await ed.flush();
		await settle();
		expect(ed.conflicts.size).toBe(0);
		expect(ed.item.note).toBe('Заказать у поставщика');
		expect(server.current.price).toBe(260000);
		ed.dispose();
	});

	it.each([new ApiError(404, 'not_found', 'Позиция не найдена', null), deletedItem()])(
		'не предлагает повторно сохранять удалённую позицию при $code',
		async (error) => {
			const server = fakeServer(item());
			const ed = createStockEditor(server.current, { api: server.api });
			server.api.updateStockItem.mockRejectedValue(error);
			ed.autosave.edit('note', 'x');
			await expect(ed.flush()).resolves.toBe(false);
			expect(ed.lost).toBe('позиция удалена');
			ed.dispose();
		}
	);

	it('позволяет исправить данные, если у отказа нет сведений об удалении', async () => {
		const server = fakeServer(item());
		const ed = createStockEditor(server.current, { api: server.api });
		const error = deletedItem();
		Reflect.deleteProperty(error.body!, 'fields');
		server.api.updateStockItem.mockRejectedValue(error);
		ed.autosave.edit('note', 'x');
		await expect(ed.flush()).resolves.toBe(false);
		expect(ed.lost).toBeNull();
		ed.dispose();
	});

	it('an action on a stale version (a deletion) is retried once on the newest one', async () => {
		const server = fakeServer(item({ quantity: 5 }));
		const ed = createStockEditor(server.current, { api: server.api });
		server.elsewhere({ quantity: 4 });
		const act = vi.fn(async (version: number) => {
			if (version !== server.current.version) throw conflict();
			return server.current;
		});
		await ed.run(act);
		expect(act.mock.calls.map((c) => c[0])).toEqual([1, 2]);
		expect(ed.item.version).toBe(2);
		ed.dispose();
	});
});

it('сохраняет свой список поверх чужого только после решения конфликта', async () => {
	const server = fakeServer(item());
	const ed = createStockEditor(server.current, { api: server.api });
	const mine = [{ brand: 'Кит', model: 'A1' }];
	const theirs = [{ brand: 'Кит', model: 'A2' }];
	server.elsewhere({ compatibility: theirs });
	ed.autosave.commit('compatibility', mine);
	await expect(ed.flush()).resolves.toBe(false);
	expect(ed.conflicts.get('compatibility')).toEqual({ mine, theirs });
	expect(ed.current.compatibility).toEqual(mine);
	ed.keep('compatibility');
	await ed.flush();
	expect(server.api.updateStockItem).toHaveBeenLastCalledWith(7, 2, { compatibility: mine });
	ed.dispose();
});
