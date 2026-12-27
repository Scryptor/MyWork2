// @vitest-environment node
import { beforeEach, expect, it, vi } from 'vitest';
import type { StockLoadInput } from '$api/StockLoadInput';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import { ApiError } from '#lib/api/client.js';
import { both, create, free, insert, preview, ready } from './fixtures.test-helper.js';
import { createLoadReview } from './review.svelte.js';

const send = vi.hoisted(() =>
	vi.fn<(input: StockLoadInput, signal: AbortSignal) => Promise<StockLoadPreview>>()
);
vi.mock('#lib/api/stock-catalog.js', () => ({ previewStockLoad: send }));
beforeEach(() => {
	send.mockReset();
});
const input: StockLoadInput = {
	options: both,
	rows: [{ source_row: 2, name: 'Модуль', sku: 'N-21' }]
};
const two = ready(2, { choice: create, allowed: ['insert', 'create', 'link'], item_price: 0 });

it('Видимая часть и весь фильтр — 205 строк меняются вместе, соседняя сохраняет выбор', async () => {
	const r = createLoadReview();
	const rows = Array.from({ length: 206 }, (_, i) => ({
		source_row: i + 2,
		name: i === 100 ? 'Фонарь' : 'Модуль ' + i
	}));
	send.mockResolvedValue(preview(...rows.map((row) => ({ ...two, source_row: row.source_row }))));
	await r.check({ options: both, rows });
	r.search = 'МОДУЛЬ';
	expect(r.visible).toHaveLength(100);
	expect(r.filtered).toHaveLength(205);
	r.page = 2;
	expect(r.visible.map((row) => row.row.source_row)).toEqual([203, 204, 205, 206, 207]);
	r.selectFiltered('stock', false);
	expect(r.summary).toMatchObject({ selected: 206, insert_offers: 206, create_items: 1 });
	expect(r.bulk('stock')).toEqual({ count: 205, checked: false, indeterminate: false });
	r.choose(207, create);
	expect(r.bulk('stock').indeterminate).toBe(true);
	r.selectFiltered('stock', false);
	r.selectFiltered('offer', false);
	r.filter = 'selected';
	expect(r.filtered).toHaveLength(0);
	r.search = '';
	expect(r.visible.map((l) => l.row.source_row)).toEqual([102]);
	expect(r.summary.selected).toBe(1);
	expect(r.confirmedRows()).toEqual([]);
	expect(send).toHaveBeenCalledTimes(1);
});

it('Проверить снова один раз, сохранить только команды с токенами и каноническим выбором', async () => {
	const r = createLoadReview();
	send
		.mockResolvedValueOnce(preview(two))
		.mockResolvedValueOnce(
			preview(ready(2, { token: 'новый', allowed: ['insert', 'create', 'link'] }))
		);
	await r.check(input);
	expect(r.confirmedRows()).toEqual([
		{ row: { ...input.rows[0], choice: create }, token: 'проверено-2' }
	]);
	r.choose(2, { ...insert, category: 'auto' });
	expect(r.needsCheck).toBe(true);
	expect(r.confirmedRows()).toEqual([]);
	await r.check();
	expect(send.mock.calls[1]![0].rows).toStrictEqual([
		{ source_row: 2, name: 'Модуль', sku: 'N-21', choice: { ...insert, category: 'auto' } }
	]);
	expect(r.confirmedRows()).toStrictEqual([
		{ row: { source_row: 2, name: 'Модуль', sku: 'N-21', choice: insert }, token: 'новый' }
	]);
	expect(input.rows[0]).not.toHaveProperty('choice');
});

it('Общая отметка не разрешает спорные обновления, раздельное создание, скрытые и запрещённые строки', async () => {
	const r = createLoadReview();
	send.mockResolvedValue(
		preview(
			ready(1, {
				choice: insert,
				allowed: ['insert', 'create_separate', 'link'],
				matches: { total: 1, examples: [] }
			}),
			{
				source_row: 2,
				status: 'compare',
				offer: free,
				differences: ['name'],
				allowed: ['update', 'create', 'link', 'use_saved']
			},
			{ source_row: 3, status: 'hidden' },
			{ source_row: 4, status: 'no_access' },
			{
				source_row: 5,
				status: 'compare',
				similar: { total: 1, examples: [{ id: 42, name: 'A', sku: '2' }] },
				allowed: ['insert']
			},
			{
				source_row: 6,
				status: 'conflict',
				conflict_with: 1,
				errors: [{ field: 'stock', code: 'duplicate', message: 'Повтор' }],
				allowed: ['create', 'insert']
			},
			ready(7, {
				choice: { ...insert, stock: { link: { id: 11, version: 3 } } },
				allowed: ['insert', 'link', 'create'],
				target: { id: 11, version: 3, display_name: 'Экран', model: '', color: '', deleted: false }
			})
		)
	);
	await r.check({
		options: both,
		rows: Array.from({ length: 7 }, (_, i) => ({ source_row: i + 1, name: 'A' + i }))
	});
	r.selectFiltered('offer', true);
	r.selectFiltered('stock', true);
	expect(r.summary).toMatchObject({
		selected: 2,
		insert_offers: 2,
		link_existing: 1,
		create_items: 0
	});
	expect(r.needsCheck).toBe(false);
	r.selectFiltered('stock', false);
	r.selectFiltered('stock', true);
	expect(r.summary.link_existing).toBe(0);
	expect(r.visible[6]!.choice?.stock).toBe('skip');
});

it('Повторная проверка не применяет выбранные изменения к другой версии предложения', async () => {
	const r = createLoadReview();
	const diff = {
		offer: { ...free, name: 'Плата' },
		allowed: ['update'] as const,
		differences: ['name'] as const
	};
	const first = ready(2, {
		...diff,
		allowed: [...diff.allowed],
		differences: [...diff.differences],
		status: 'compare'
	});
	delete first.choice;
	delete first.token;
	const update = { ...insert, offer: { update: ['name' as const] } };
	send.mockResolvedValueOnce(preview(first)).mockResolvedValueOnce(
		preview({
			...first,
			offer: { ...diff.offer, version: 9, name: 'Блок' },
			status: 'ready',
			choice: update,
			token: 'замена'
		})
	);
	await r.check(input);
	r.choose(2, update);
	await r.check();
	expect(r.confirmedRows()).toEqual([]);
	expect(r.visible[0]!.changed).toBe(true);
	expect(r.summary.selected).toBe(0);
});

it('Смена источника и правка во время проверки отменяют старый ответ, даже если он пришёл', async () => {
	const r = createLoadReview();
	const old = Promise.withResolvers<StockLoadPreview>();
	const pending = Promise.withResolvers<StockLoadPreview>();
	send
		.mockReturnValueOnce(old.promise)
		.mockResolvedValueOnce(preview(two))
		.mockReturnValueOnce(pending.promise);
	const earlier = r.check(input);
	const next = { options: both, rows: [{ source_row: 2, name: 'Другая' }] };
	await r.check(next);
	expect(send.mock.calls[0]![1].aborted).toBe(true);
	old.resolve(preview(ready(2)));
	await earlier;
	expect(r.confirmedRows()[0]!.row.name).toBe('Другая');
	expect(r.summary.create_items).toBe(1);
	r.choose(2, insert);
	const checking = r.check();
	r.correct(2, { source_row: 2, name: 'Исправленная' });
	expect(send.mock.calls[2]![1].aborted).toBe(true);
	pending.resolve(preview(two));
	await checking;
	expect(r.confirmedRows()).toEqual([]);
	expect(r.visible[0]!.row.name).toBe('Исправленная');
	expect(r.visible[0]!.choice).toBeUndefined();
});

it('Код подтверждают отдельно, после правки не уходит признак или выбор прежней строки', async () => {
	const r = createLoadReview();
	send
		.mockResolvedValueOnce(
			preview({
				source_row: 2,
				status: 'invalid',
				errors: [{ field: 'sku', code: 'confirm_number', message: 'Проверьте код' }]
			})
		)
		.mockResolvedValueOnce(preview({ ...two, choice: { ...create, confirm_numeric_sku: true } }))
		.mockResolvedValueOnce(preview(two));
	await r.check({
		options: both,
		rows: [{ source_row: 2, name: 'Плата', sku: '12', cells: [{ field: 'sku', kind: 'number' }] }]
	});
	r.choose(2, { offer: 'auto', stock: 'auto', category: 'auto', confirm_numeric_sku: true });
	await r.check();
	expect(r.confirmedRows()[0]!.row.choice?.confirm_numeric_sku).toBe(true);
	r.correct(2, { source_row: 2, name: 'Плата', sku: '0012' });
	await r.check();
	expect(send.mock.calls[2]![0].rows[0]).toStrictEqual({
		source_row: 2,
		name: 'Плата',
		sku: '0012'
	});
	expect(r.visible[0]!.original.sku).toBe('12');
});

it('Пустые строки и пропуски учитываются отдельно, сохраняется исходный номер первой ошибки', async () => {
	const r = createLoadReview();
	send.mockResolvedValueOnce(
		preview(
			{ source_row: 3, status: 'empty' },
			{
				source_row: 17,
				status: 'invalid',
				errors: [{ field: 'price', code: 'invalid', message: 'Проверьте цену' }]
			}
		)
	);
	await r.check(
		{
			options: both,
			rows: [
				{ source_row: 3, name: '' },
				{ source_row: 17, name: 'А', price: 'нет' }
			]
		},
		14
	);
	expect(r.summary).toMatchObject({ empty: 15, skipped: 16, selected: 0 });
	expect(r.firstError).toBe(17);
	expect(r.confirmedRows()).toEqual([]);
});

it('Предел запроса 16 МиБ действует по байтам UTF-8 и при HTTP 413', async () => {
	const r = createLoadReview();
	await r.check({ options: both, rows: [{ name: 'я'.repeat(8 * 1024 * 1024), source_row: 1 }] });
	expect(r.error).toMatch(/16 МиБ.*разделите/i);
	expect(send).not.toHaveBeenCalled();
	send.mockRejectedValueOnce(new ApiError(413, 'validation', 'Слишком много', null));
	await r.check(input);
	expect(r.error).toMatch(/16 МиБ.*разделите/i);
	expect(r.confirmedRows()).toEqual([]);
});

it('Не подтверждает неполный ответ или другую строку', async () => {
	const r = createLoadReview();
	send
		.mockResolvedValueOnce(preview(ready(3)))
		.mockResolvedValueOnce(preview({ ...two, token: '' }));
	await r.check(input);
	expect(r.error).not.toBe('');
	expect(r.confirmedRows()).toEqual([]);
	await r.check(input);
	expect(r.error).not.toBe('');
	expect(r.confirmedRows()).toEqual([]);
});

it('После снятия спорного варианта повторная общая отметка не создаёт конфликт заново', async () => {
	const r = createLoadReview();
	const rows = [
		{ name: 'Плата', source_row: 1, sku: '32' },
		{ name: 'Модуль', source_row: 2, sku: '32' }
	];
	send
		.mockResolvedValueOnce(
			preview(
				{ source_row: 1, status: 'conflict', conflict_with: 2 },
				{ source_row: 2, status: 'conflict', conflict_with: 1 }
			)
		)
		.mockResolvedValueOnce(
			preview(ready(1), { source_row: 2, status: 'skipped', allowed: ['insert', 'create'] })
		);
	await r.check({ options: both, rows });
	r.choose(2, { offer: 'skip', stock: 'skip', category: 'auto' });
	await r.check();
	r.selectFiltered('offer', true);
	r.selectFiltered('stock', true);
	expect(r.summary.selected).toBe(1);
	expect(r.needsCheck).toBe(false);
});

it('После снятия справочника у новой строки создание остаётся самостоятельным, связь с существующей снимается', async () => {
	const r = createLoadReview();
	send.mockResolvedValueOnce(
		preview(
			two,
			ready(3, {
				choice: { ...insert, stock: { link: { id: 42, version: 3 } } },
				allowed: ['insert', 'link', 'create'],
				target: { id: 42, version: 3, display_name: 'Старый', model: '', color: '', deleted: false }
			})
		)
	);
	await r.check({ options: both, rows: [...input.rows, { source_row: 3, name: 'Вторая' }] });
	r.selectFiltered('offer', false);
	expect(r.visible[0]!.choice).toMatchObject({ offer: 'skip', stock: 'create' });
	expect(r.visible[1]!.choice).toMatchObject({ offer: 'skip', stock: 'skip' });
	expect(r.summary).toMatchObject({ selected: 1, link_existing: 0, create_items: 1 });
});

it('50 000 исходных строк остаются постраничными, пределы не заполняются полями автонастройки', async () => {
	const r = createLoadReview();
	const rows = Array.from({ length: 50000 }, (_, i) => ({ source_row: i + 2, name: 'Плата ' + i }));
	send.mockResolvedValueOnce(preview(...rows.map((row) => ready(row.source_row))));
	await r.check({ options: { ...both, stock: false }, rows });
	expect(r.visible).toHaveLength(100);
	expect(r.lastPage).toBe(499);
	r.jumpTo(50001);
	expect(r.visible.at(-1)?.row.source_row).toBe(50001);
	r.selectFiltered('offer', false);
	expect(r.summary.skipped).toBe(50000);
	expect(send).toHaveBeenCalledTimes(1);
	expect(send.mock.calls[0]![0].rows.at(-1)).toStrictEqual({
		source_row: 50001,
		name: 'Плата 49999'
	});
});

it('Промежуточный конфликт без choice при смене версии не позволяет применить старое обновление цены', async () => {
	const r = createLoadReview();
	const options = { ...both, use_price: true };
	const rows = [
		{ source_row: 2, name: 'Модуль', sku: 'D-1', price: '100' },
		{ source_row: 3, name: 'Модуль', sku: 'D-2' }
	];
	const update = { ...create, offer: { update: ['price' as const] } };
	const offer = { ...free, price: 5000 };
	const newer = { ...offer, price: 6000, version: 9 };
	const issue = { field: 'stock', code: 'duplicate', message: 'Оставьте создание одной позиции' };
	send
		.mockResolvedValueOnce(
			preview(
				{
					source_row: 2,
					status: 'compare',
					offer,
					price: 10000,
					differences: ['price'],
					allowed: ['update', 'create', 'use_saved']
				},
				ready(3, { choice: create, item_price: 0 })
			)
		)
		.mockResolvedValueOnce(
			preview(
				{
					source_row: 2,
					status: 'conflict',
					offer: newer,
					price: 10000,
					differences: ['price'],
					allowed: ['update', 'create'],
					conflict_with: 3,
					errors: [issue]
				},
				{ source_row: 3, status: 'conflict', conflict_with: 2, errors: [issue] }
			)
		)
		.mockImplementationOnce(async (body) =>
			preview(
				body.rows[0]!.choice?.offer === 'skip'
					? { source_row: 2, status: 'skipped', offer: newer }
					: ready(2, { choice: update, offer: newer, item_price: 10000 }),
				ready(3)
			)
		);
	await r.check({ options, rows });
	r.choose(2, update);
	await r.check();
	const conflict = r.visible[0]!;
	r.choose(3, insert);
	await r.check();
	expect(r.confirmedRows().map((row) => row.row.source_row)).toEqual([3]);
	expect(conflict.changed).toBe(true);
	expect(send.mock.calls[2]![0].rows[0]?.choice).toEqual({
		offer: 'skip',
		stock: 'skip',
		category: 'auto'
	});
});

it('Впервые найденное предложение после подтверждения числового кода сохраняет подтверждение', async () => {
	const r = createLoadReview();
	const choice = { ...create, offer: 'skip' as const, confirm_numeric_sku: true };
	send
		.mockResolvedValueOnce(
			preview({
				source_row: 2,
				status: 'invalid',
				errors: [{ field: 'sku', code: 'confirm_number', message: 'Проверьте код' }]
			})
		)
		.mockResolvedValueOnce(
			preview(ready(2, { choice, offer: free, allowed: ['create', 'link'], item_price: 0 }))
		);
	await r.check({
		options: both,
		rows: [{ source_row: 2, name: 'Модуль', sku: '12', cells: [{ field: 'sku', kind: 'number' }] }]
	});
	r.choose(2, { offer: 'auto', stock: 'auto', category: 'auto', confirm_numeric_sku: true });
	await r.check();
	expect(r.visible[0]!.changed).toBe(false);
	expect(r.confirmedRows()[0]?.row.choice).toEqual(choice);
});

it('после частичной записи остаток сохраняет ручной выбор и сверяет версию предложения', async () => {
	const review = createLoadReview();
	const link = { ...insert, offer: 'skip' as const, stock: { link: { id: 8, version: 2 } } };
	const line = ready(3, { choice: link, offer: free });
	send
		.mockResolvedValueOnce(preview(two, line))
		.mockResolvedValueOnce(preview(two, line))
		.mockResolvedValueOnce(preview({ ...line, offer: { ...free, version: 9 } }));
	await review.check({ ...input, rows: [...input.rows, { source_row: 3, name: 'Плата' }] });
	review.choose(3, link);
	await review.check();
	review.keepRemaining(new Set([3]));
	expect(review.selection()).toBeUndefined();
	await review.check();
	expect(send.mock.calls[2]![0].rows).toEqual([{ source_row: 3, name: 'Плата', choice: link }]);
	expect(review.visible[0]?.changed).toBe(true);
	expect(review.selection()).toBeUndefined();
});

it('выключение склада оставляет только решение по предложению и сохраняет исходную версию для сверки', async () => {
	const r = createLoadReview();
	const choice = { ...create, offer: { update: ['price' as const] }, category: { id: 5 } };
	const line = ready(2, { offer: free, choice });
	send
		.mockResolvedValueOnce(preview(line))
		.mockResolvedValueOnce(preview(line))
		.mockResolvedValueOnce(
			preview(
				ready(2, { offer: { ...free, version: 9 }, choice: { ...insert, offer: choice.offer } })
			)
		);
	await r.check(input);
	r.choose(2, choice);
	await r.check();
	r.updateOptions({ ...both, stock: false });
	await r.check();
	expect(send.mock.calls[2]![0].rows[0]?.choice).toEqual({
		offer: choice.offer,
		stock: 'skip',
		category: 'auto'
	});
	expect(r.visible[0]?.changed).toBe(true);
	expect(r.selection()).toBeUndefined();
});

it('Добавление склада запрашивает автоматическое создание для выбранного предложения и сверяет его версию', async () => {
	const review = createLoadReview();
	const update = { update: ['price' as const] };
	const line = ready(2, { choice: { ...insert, offer: update }, offer: free });
	send
		.mockResolvedValueOnce(preview(line))
		.mockResolvedValueOnce(
			preview(ready(2, { choice: { ...create, offer: update }, offer: { ...free, version: 9 } }))
		);
	await review.check({ ...input, options: { ...both, stock: false } });
	review.choose(2, { ...insert, category: 'auto', offer: update, confirm_numeric_sku: true });
	review.updateOptions(both);
	expect(review.selection()).toBeUndefined();
	await review.check();
	expect(send.mock.calls[1]![0].rows[0]?.choice).toEqual({
		offer: update,
		stock: 'auto',
		category: 'auto',
		confirm_numeric_sku: true
	});
	expect(review.visible[0]?.changed).toBe(true);
	expect(review.selection()).toBeUndefined();
});

it('Смена поставщика сохраняет правки и пропуски, исключает ручную замену полей и связь старого предложения', async () => {
	const review = createLoadReview();
	const rows = [
		{ source_row: 2, name: 'Плата', sku: 'D-1' },
		{ source_row: 3, name: 'Рамка', sku: 'D-2' },
		{ source_row: 4, name: 'Шлейф', sku: 'D-3' }
	];
	const first = ready(2, { offer: free });
	const skipped = { source_row: 3, status: 'skipped' as const };
	send
		.mockResolvedValueOnce(preview(first, ready(3), ready(4)))
		.mockResolvedValueOnce(preview(ready(2), skipped, ready(4)));
	await review.check({ options: both, rows });
	review.choose(2, {
		offer: { update: ['name'] },
		stock: { link: { id: 22, version: 1 } },
		category: 'auto'
	});
	review.toggle(3, 'offer', false);
	review.correct(4, { source_row: 4, name: 'Шлейф S2', sku: 'D-3' });
	review.updateOptions({ ...both, supplier: 'Спектр' });
	await review.check();
	expect(send.mock.calls[1]![0].rows).toEqual([
		rows[0],
		{ ...rows[1], choice: { offer: 'skip', stock: 'skip', category: 'auto' } },
		{ source_row: 4, name: 'Шлейф S2', sku: 'D-3' }
	]);
	expect(review.visible[0]?.changed).toBe(false);
});

it.each(['auto', 'skip'] as const)(
	'после частичной записи сохраняет добавление предложения при выборе склада %s',
	async (stock) => {
		const review = createLoadReview();
		const remaining = {
			source_row: 3,
			name: 'Модуль',
			sku: 'N-22',
			...(stock === 'skip'
				? { choice: { offer: 'auto' as const, stock, category: 'auto' as const } }
				: {})
		};
		send
			.mockResolvedValueOnce(preview(two, ready(3, { choice: stock === 'skip' ? insert : create })))
			.mockResolvedValueOnce(preview(ready(3)));
		await review.check({ ...input, rows: [...input.rows, remaining] });
		review.keepRemaining(new Set([3]));
		await review.check();
		expect(send.mock.calls[1]![0].rows[0]!.choice).toEqual({
			offer: 'insert',
			stock,
			category: 'auto'
		});
		expect(review.visible[0]!.manualOffer).toBeFalsy();
		expect(review.visible[0]!.manualStock).toBeFalsy();
	}
);

it('переход к ошибке минует исправленные и пропущенные строки даже после проверки', async () => {
	const review = createLoadReview();
	const bad = {
		source_row: 2,
		status: 'invalid' as const,
		errors: [{ field: 'price', code: 'invalid', message: 'Проверьте цену' }]
	};
	const request = { ...input, rows: [...input.rows, { source_row: 5, name: 'Хвост' }] };
	send.mockResolvedValue(preview(bad, { source_row: 5, status: 'invalid' }));
	await review.check(request);
	expect(review.firstError).toBe(2);
	review.correct(2, { ...input.rows[0]!, price: '12' });
	expect(review.firstError).toBe(5);
	await review.check(request);
	review.choose(2, { offer: 'skip', stock: 'skip', category: 'auto' });
	expect(review.firstError).toBe(5);
	await review.check();
	expect(review.firstError).toBe(5);
});

it('изменение версии требует проверки даже при вынужденном пропуске', async () => {
	const review = createLoadReview();
	const line = ready(2, { offer: free, choice: { ...insert, offer: { update: ['price'] } } });
	send
		.mockResolvedValueOnce(preview(line))
		.mockResolvedValueOnce(preview({ ...line, offer: { ...free, version: 21 } }));
	await review.check(input);
	review.choose(2, line.choice!);
	await review.check();
	expect(review.visible[0]!.changed).toBe(true);
	expect(review.firstError).toBe(2);
});

it('общее подтверждение числовых артикулов сохраняет пропуски и фильтр', async () => {
	const review = createLoadReview();
	const rows = Array.from({ length: 206 }, (_, i) => ({
		source_row: i + 2,
		name: i === 100 ? 'Фонарь' : 'Шлейф ' + i,
		sku: String(i + 200),
		cells: [{ field: 'sku' as const, kind: 'number' as const }]
	}));
	const result = preview(
		...rows.map(({ source_row }) => ({
			source_row,
			status: 'invalid' as const,
			errors: [{ field: 'sku', code: 'confirm_number', message: 'Сверьте код' }]
		}))
	);
	send.mockResolvedValue(result);
	await review.check({ options: both, rows });
	review.search = 'Шлейф';
	review.choose(207, { offer: 'skip', stock: 'skip', category: 'auto' });
	review.choose(3, { offer: 'auto', stock: 'skip', category: 'auto' });
	review.confirmNumericSkus();
	expect(review.needsCheck).toBe(true);
	expect(review.filtered.filter((line) => line.choice?.confirm_numeric_sku)).toHaveLength(204);
	expect(review.filtered[1]?.requested).toEqual({
		offer: 'auto',
		stock: 'skip',
		category: 'auto',
		confirm_numeric_sku: true
	});
	expect(review.filtered.some((line) => line.manualOffer || line.manualStock)).toBe(false);
	await review.check();
	const sent = send.mock.calls[1]![0].rows;
	expect(sent.filter((row) => row.choice?.confirm_numeric_sku)).toHaveLength(204);
	expect(sent[100]!.choice).toBeUndefined();
	expect(sent.at(-1)?.choice).toEqual({ offer: 'skip', stock: 'skip', category: 'auto' });
});

it('общее подтверждение исключает исправленную строку, ошибку цены и текстовый код', async () => {
	const review = createLoadReview();
	const rows = [2, 3, 4, 5].map((source_row) => ({
		source_row,
		name: 'Шлейф',
		sku: String(source_row),
		...(source_row !== 5 ? { cells: [{ field: 'sku' as const, kind: 'number' as const }] } : {})
	}));
	send.mockResolvedValue(
		preview(
			...rows.map(({ source_row }) => ({
				source_row,
				status: 'invalid' as const,
				errors: [
					{
						field: source_row === 4 ? 'price' : 'sku',
						code: source_row === 4 ? 'invalid' : 'confirm_number',
						message: 'Сверьте'
					}
				]
			}))
		)
	);
	await review.check({ options: both, rows });
	review.correct(3, { ...rows[1]!, name: 'Замена' });
	review.confirmNumericSkus();
	expect(
		review.filtered
			.filter((line) => line.requested?.confirm_numeric_sku)
			.map((line) => line.row.source_row)
	).toEqual([2]);
});
