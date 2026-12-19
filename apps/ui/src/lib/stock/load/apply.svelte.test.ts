import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { StockLoadBatch } from '$api/StockLoadBatch';
import type { StockLoadResult } from '$api/StockLoadResult';
import type { StockLoadInput } from '$api/StockLoadInput';
import { ApiError } from '#lib/api/client.js';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { access, invalid } from '../catalog/offers.test-helper.js';
import { both, create, free, insert, preview, ready } from './fixtures.test-helper.js';
import { createLoadWriter, splitBatches } from './apply.svelte.js';

vi.mock('$app/navigation', () => ({ afterNavigate: vi.fn() }));
vi.mock('$app/state', () => ({ navigating: { to: null } }));
const send = vi.hoisted(() => vi.fn<(body: StockLoadBatch) => Promise<StockLoadResult>>());
vi.mock('#lib/api/stock-catalog.js', () => ({ applyStockLoad: send }));

function data(count = 1001) {
	const input: StockLoadInput = {
		options: both,
		rows: Array.from({ length: count }, (_, i) => ({ source_row: i + 2, name: 'Шлейф ' + i }))
	};
	const checked = preview(...input.rows.map((r) => ready(r.source_row)));
	return { input, checked };
}
function batches(count = 1001) {
	const { input, checked } = data(count);
	return splitBatches(checked, input, null);
}
function saved(b: StockLoadBatch): StockLoadResult {
	const rows = b.rows.map(({ row }) => ({
		source_row: row.source_row,
		offer_id: row.source_row + 100,
		item_id: null
	}));
	const { summary } = preview(...rows.map(({ source_row }) => ready(source_row)));
	return { summary, rows };
}
beforeEach(() => {
	access();
	setToken('first', true, 1);
	send.mockReset().mockImplementation(async (b) => saved(b));
});
afterEach(() => clearToken());

it('1001 строка даёт 500 + 500 + 1 с одним номером загрузки и разными ключами', () => {
	const parts = batches();
	expect(parts.map((b) => b.rows.length)).toEqual([500, 500, 1]);
	expect(parts.map((b) => b.batch_no)).toEqual([1, 2, 3]);
	expect(parts.every((b) => b.batch_count === 3 && b.load_id === parts[0]!.load_id)).toBe(true);
	expect(new Set([...parts.map((b) => b.request_key), parts[0]!.load_id]).size).toBe(4);
	expect(parts[2]!.rows[0]).toEqual({
		row: { source_row: 1002, name: 'Шлейф 1000', choice: insert },
		token: 'проверено-1002'
	});
	expect(parts[0]).not.toHaveProperty('acknowledged_import_id');
});
it('только канонические решения в исходном порядке, подтверждение конкретного переноса', () => {
	const { input } = data(3);
	const checked = preview(
		ready(2, { choice: create }),
		{ source_row: 3, status: 'skipped' },
		ready(4)
	);
	checked.pending_import_id = 23;
	const [b] = splitBatches(checked, input, 23);
	expect(b?.rows.map((r) => r.row.source_row)).toEqual([2, 4]);
	expect(b?.acknowledged_import_id).toBe(23);
	expect(b?.rows[0]?.row.choice).toEqual(create);
});
it('длинная кириллица делит по байтам раньше 500, включая всю оболочку и экранирование', () => {
	const { input, checked } = data(500);
	for (const r of input.rows)
		Object.assign(r, { category_path: 'Я'.repeat(1000), brand: 'К'.repeat(180) + '"' });
	const parts = splitBatches(checked, input, null);
	expect(parts).toHaveLength(2);
	expect(parts.flatMap((b) => b.rows)).toHaveLength(500);
	for (const part of parts)
		expect(new TextEncoder().encode(JSON.stringify(part)).length).toBeLessThanOrEqual(1024 * 1024);
	input.rows[0]!.name = 'ю'.repeat(524288);
	expect(() => splitBatches(checked, input, null)).toThrow(/1 МиБ/);
});
it('обрыв после фиксации второй части, повтор только по команде с прежним телом и ключом', async () => {
	const writer = createLoadWriter();
	const parts = batches();
	send.mockImplementationOnce(async (b) => saved(b)).mockRejectedValueOnce(new Error());
	await writer.start(parts);
	expect(writer.done).toBe(500);
	expect(writer.uncertain).toBe(true);
	expect(send).toHaveBeenCalledTimes(2);
	const body = JSON.stringify(send.mock.calls[1]![0]);
	parts[1]!.rows[0]!.row.name = 'Поздняя правка';
	await writer.start(batches(1));
	expect(send).toHaveBeenCalledTimes(2);
	await writer.retry();
	expect(JSON.stringify(send.mock.calls[2]![0])).toBe(body);
	expect(send).toHaveBeenCalledTimes(4);
	expect(writer.done).toBe(1001);
	expect(writer.uncertain).toBe(false);
	expect(writer.summary.insert_offers).toBe(1001);
});
it.each([
	invalid('rows', 'stale', 'Строки изменились'),
	new ApiError(403, 'forbidden', 'Нет права', null),
	new ApiError(413, 'validation', 'Ошибка', null)
])('однозначный отказ во второй части останавливает очередь при $status', async (error) => {
	const writer = createLoadWriter();
	send.mockImplementationOnce(async (b) => saved(b)).mockRejectedValueOnce(error);
	await writer.start(batches());
	await writer.retry();
	expect(send).toHaveBeenCalledTimes(2);
	expect(writer.done).toBe(500);
	expect(writer.uncertain).toBe(false);
	expect(writer.error).toContain(
		error.status === 413 ? '1 МиБ' : error.status === 422 ? 'Строки изменились' : 'Нет права'
	);
});
it('отзыв права после обрыва не подтверждает отказ первой попытки', async () => {
	const writer = createLoadWriter();
	send
		.mockRejectedValueOnce(new Error())
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права', null));
	await writer.start(batches(1));
	await writer.retry();
	expect(writer.uncertain).toBe(true);
	expect(writer.done).toBe(0);
	access(['stock_view', 'stock_edit']);
	await writer.retry();
	expect(send).toHaveBeenCalledTimes(2);
	expect(writer.uncertain).toBe(true);
});
it.each(['другой пользователь', 'выход в другой вкладке', 'закрытие формы', 'новый сеанс'])(
	'не продолжает очередь при смене контекста и не принимает запоздалый ответ (%s)',
	async (reason) => {
		const writer = createLoadWriter();
		const pending = Promise.withResolvers<StockLoadResult>();
		send.mockReturnValueOnce(pending.promise);
		const parts = batches();
		const run = writer.start(parts);
		if (reason === 'другой пользователь')
			localStorage.setItem('mw.session', JSON.stringify({ token: 'other', user_id: 2 }));
		else if (reason === 'выход в другой вкладке') localStorage.removeItem('mw.session');
		else if (reason === 'закрытие формы') writer.dispose();
		else resetSession();
		pending.resolve(saved(parts[0]!));
		await run;
		await writer.retry();
		expect(send).toHaveBeenCalledTimes(1);
		expect(writer.done).toBe(0);
		expect(writer.uncertain).toBe(false);
	}
);
it('остановка после первой части не даёт отправить следующую или начать вторую очередь', async () => {
	const writer = createLoadWriter();
	const parts = batches();
	const pending = Promise.withResolvers<StockLoadResult>();
	send.mockReturnValueOnce(pending.promise);
	const run = writer.start(parts);
	expect(writer.pending).toBe(true);
	await writer.start(parts);
	await writer.retry();
	writer.stopAfterBatch();
	pending.resolve(saved(parts[0]!));
	await run;
	expect(writer.done).toBe(500);
	expect(writer.pending).toBe(false);
	expect(writer.stopped).toBe(true);
	expect(send).toHaveBeenCalledTimes(1);
});
it('не начинает следующую часть после отзыва права на добавление', async () => {
	const writer = createLoadWriter();
	send.mockImplementationOnce(async (b) => {
		access(['stock_view', 'stock_edit']);
		return saved(b);
	});
	await writer.start(batches());
	expect(writer.done).toBe(500);
	expect(send).toHaveBeenCalledTimes(1);
	expect(writer.error).toBeTruthy();
});
it.each([
	'лишняя позиция',
	'нет предложения',
	'неполные счётчики',
	'неверные счётчики',
	'ложный пропуск'
])('противоречивый успех не подтверждает часть (%s)', async (reason) => {
	const writer = createLoadWriter();
	send.mockImplementationOnce(async (b) => {
		const result = saved(b);
		if (reason === 'лишняя позиция') result.rows[0]!.item_id = 5;
		if (reason === 'нет предложения') result.rows[0]!.offer_id = null;
		if (reason === 'неполные счётчики') Reflect.deleteProperty(result.summary, 'update_offers');
		if (reason === 'неверные счётчики') result.summary.insert_offers--;
		if (reason === 'ложный пропуск') result.summary.skipped++;
		return result;
	});
	await writer.start(batches());
	expect(writer.done).toBe(0);
	expect(writer.uncertain).toBe(true);
	expect(send).toHaveBeenCalledTimes(1);
});
it.each([
	[null, 418],
	[56, 418],
	[55, null],
	[55, 419],
	[55, 418]
])(
	'при связи без изменения сверяет оба номера с выбором, предложение %s, позиция %s',
	async (offer_id, item_id) => {
		const { input } = data(1);
		const checked = preview(
			ready(2, {
				offer: free,
				choice: { ...insert, offer: 'skip', stock: { link: { id: 418, version: 1 } } }
			})
		);
		const writer = createLoadWriter();
		send.mockResolvedValueOnce({
			summary: checked.summary,
			rows: [{ source_row: 2, offer_id, item_id }]
		});
		await writer.start(splitBatches(checked, input, null), checked);
		const ok = offer_id === 55 && item_id === 418;
		expect(writer.uncertain).toBe(!ok);
		expect(writer.done).toBe(ok ? 1 : 0);
	}
);

it('завершённую очередь нельзя повторно подтвердить даже после получения ответа', async () => {
	const writer = createLoadWriter();
	const parts = batches(1);
	await writer.start(parts);
	await writer.start(parts);
	expect(writer.done).toBe(1);
	expect(send).toHaveBeenCalledTimes(1);
});

it('после обрыва отказ до чтения ключа не разрешает заменить команду', async () => {
	const writer = createLoadWriter();
	send
		.mockRejectedValueOnce(new Error())
		.mockRejectedValueOnce(new ApiError(413, 'validation', 'Размер', null));
	await writer.start(batches(1));
	await writer.retry();
	expect(writer.uncertain).toBe(true);
	await writer.start(batches(1));
	expect(send).toHaveBeenCalledTimes(2);
});

it.each(['offer_id', 'item_id'] as const)(
	'повтор нового %s в своей и предыдущей части не принимается, точный повтор учитывает номера один раз',
	async (field) => {
		const writer = createLoadWriter();
		const { input, checked } = data(1001);
		for (const line of checked.rows) line.choice = create;
		checked.summary.create_items = 1001;
		const parts = splitBatches(checked, input, null);
		function reply(batch: StockLoadBatch) {
			const answer = saved(batch);
			answer.summary.create_items = batch.rows.length;
			for (const row of answer.rows) row.item_id = row.source_row + 100;
			return answer;
		}
		send
			.mockImplementationOnce(async (b) => {
				const result = reply(b);
				result.rows.at(-1)![field] = result.rows[0]![field];
				return result;
			})
			.mockImplementationOnce(async (b) => reply(b))
			.mockImplementationOnce(async (b) => {
				const result = reply(b);
				result.rows.at(-1)![field] = 102;
				return result;
			})
			.mockImplementation(async (b) => reply(b));
		await writer.start(parts, checked);
		expect(writer.uncertain).toBe(true);
		expect(writer.done).toBe(0);
		expect(writer.created).toHaveLength(0);
		expect(send).toHaveBeenCalledTimes(1);
		await writer.retry();
		expect(writer.uncertain).toBe(true);
		expect(writer.done).toBe(500);
		expect(writer.created).toHaveLength(500);
		expect(send).toHaveBeenCalledTimes(3);
		await writer.retry();
		expect(writer.uncertain).toBe(false);
		expect(writer.done).toBe(1001);
		expect(writer.created).toHaveLength(1001);
		expect(send.mock.calls.map(([b]) => b.batch_no)).toEqual([1, 1, 2, 2, 3]);
	}
);
it('разные предложения можно связать с одной действующей позицией', async () => {
	const writer = createLoadWriter();
	const { input, checked } = data(2);
	for (const line of checked.rows)
		line.choice = { ...insert, stock: { link: { id: 418, version: 3 } } };
	checked.summary.link_existing = 2;
	send.mockResolvedValueOnce({
		summary: checked.summary,
		rows: checked.rows.map(({ source_row }) => ({ source_row, offer_id: source_row, item_id: 418 }))
	});
	await writer.start(splitBatches(checked, input, null), checked);
	expect(writer.done).toBe(2);
	expect(writer.uncertain).toBe(false);
	expect(writer.created).toHaveLength(0);
});
