import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import type { StockReport } from '$api/StockReport';
import type { StockReportRow } from '$api/StockReportRow';
import { ApiError } from '#lib/api/client.js';
import StockReportView from './StockReport.svelte';
import { menuCommand } from './menu.test-helper.js';

const api = vi.hoisted(() => ({
	stockReport: vi.fn(),
	postStockOperation: vi.fn(),
	watchListChanges: vi.fn()
}));
vi.mock('#lib/api/reports.js', () => api);
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: () => true, stockOperationsSupported: true }
}));

const row: StockReportRow = {
	id: 21,
	stock_item_id: 14,
	item_name: 'Плата тестовая',
	created_at: '2026-12-19T12:15:00',
	point_id: 1,
	point: 'Центр',
	kind: 'supplier_refund',
	quantity: 1,
	unit_price: 150000,
	delta: -1,
	cash: 120000,
	loss: 30000,
	note: 'Дефект крепления',
	employee: 'Мастер',
	settles_id: null,
	reverses_id: null,
	version: 4,
	deleted: false,
	can_reverse: true
};
const query = { from: '2026-12-19', point_id: 1 };
const blank: StockReport = {
	items: [],
	total: 0,
	totals: { received: 0, removed: 0, purchases: 0, refunds: 0, losses: 0 },
	open_returns: []
};
const data: StockReport = {
	total: 1,
	items: [row],
	totals: { ...blank.totals, removed: 1, refunds: 120000, losses: 30000 },
	open_returns: [
		{
			id: 11,
			stock_item_id: 7,
			point_id: 1,
			point: 'Центр',
			item_name: 'Контроллер',
			quantity: 3,
			created_at: '2026-12-01T11:00:00',
			unit_price: 25000,
			note: 'Ожидаем замену'
		}
	]
};
beforeEach(() => {
	vi.resetAllMocks();
	api.watchListChanges.mockReturnValue(() => {});
	api.stockReport.mockResolvedValue(data);
});

it('видны итоги периода, предыдущий открытый возврат и ссылки на карточки', async () => {
	render(StockReportView, { query });
	const summary = await screen.findByRole('region', { name: 'Итоги склада' });
	expect(summary).toHaveTextContent(/Возмещения\s*1 200 ₽/);
	expect(summary).toHaveTextContent(/Потери\s*300 ₽/);
	expect(screen.getByRole('link', { name: 'Контроллер' })).toHaveAttribute('href', '/stock?item=7');
	expect(screen.getByRole('link', { name: 'Плата тестовая' })).toHaveAttribute(
		'href',
		'/stock?item=14'
	);
	expect(screen.getByText('Дефект крепления')).toBeVisible();
	expect(screen.getByText('Ожидаем замену')).toBeVisible();
	expect(api.stockReport).toHaveBeenCalledWith(
		{ ...query, offset: 0, limit: 100 },
		expect.any(AbortSignal)
	);
});

it('в возвратах и движениях копирует сумму отдельно, в строке нет кнопки отмены', async () => {
	userEvent.setup();
	render(StockReportView, { query });
	for (const [name, text] of [
		['Открытые возвраты', '750 ₽'],
		['Операции за период', '1 500 ₽'],
		['Операции за период', '300 ₽']
	] as const) {
		const region = await screen.findByRole('region', { name });
		const cell = within(region).getByText(text, { exact: true });
		const copy = await menuCommand(cell, 'Скопировать значение ячейки');
		await copy();
		expect((await navigator.clipboard.readText()).replace(/\s/g, ' ')).toBe(text);
	}
	const line = await menuCommand(screen.getByText('Дефект крепления'), 'Скопировать строку');
	await line();
	expect(await navigator.clipboard.readText()).toContain('Плата тестовая');
	expect(await navigator.clipboard.readText()).not.toContain('Отменить');
});

it('при слишком большой сумме не подменяет потери нулём и сохраняет отмену', async () => {
	api.stockReport.mockResolvedValueOnce({ ...data, totals: { ...data.totals, losses: null } });
	render(StockReportView, { query });
	const summary = await screen.findByRole('region', { name: 'Итоги склада' });
	expect(summary).toHaveTextContent(/Потери\s*—/);
	expect(summary).toHaveTextContent(/Возмещения\s*1 200 ₽/);
	expect(summary).toHaveTextContent(/слишком велик/);
	expect(screen.getByRole('button', { name: 'Отменить операцию №21' })).toBeEnabled();
});

it('отмена требует причину и одновременно исправляет запасы и кассу', async () => {
	const ui = userEvent.setup();
	api.stockReport.mockResolvedValueOnce(data).mockResolvedValueOnce(blank);
	api.postStockOperation.mockResolvedValueOnce({});
	render(StockReportView, { query });
	await ui.click(await screen.findByRole('button', { name: 'Отменить операцию №21' }));
	const modal = await screen.findByRole('dialog');
	expect(modal).toHaveTextContent('+1 шт.');
	expect(modal).toHaveTextContent('−1 200 ₽');
	expect(modal).toHaveTextContent('−300 ₽');
	const confirm = within(modal).getByRole('button', { name: 'Подтвердить отмену' });
	expect(confirm).toBeDisabled();
	await ui.type(within(modal).getByRole('textbox', { name: /Причина/ }), 'Ошибка ввода');
	await ui.click(confirm);
	expect(await screen.findByText('За этот период складских операций нет')).toBeVisible();
	expect(api.postStockOperation).toHaveBeenCalledTimes(1);
	expect(api.postStockOperation).toHaveBeenCalledWith(14, {
		request_key: expect.any(String),
		version: 4,
		note: 'Ошибка ввода',
		operation: { kind: 'reverse', operation_id: 21 }
	});
});

it('не оставляет итоги и данные выбранной операции после отзыва прав', async () => {
	const ui = userEvent.setup();
	api.stockReport
		.mockResolvedValueOnce(data)
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет доступа', null));
	render(StockReportView, { query });
	await ui.click(await screen.findByRole('button', { name: 'Отменить операцию №21' }));
	const refresh = api.watchListChanges.mock.calls[0]![1];
	refresh();
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	expect(screen.getByRole('alert')).toHaveTextContent('Нет доступа');
	expect(screen.queryByRole('region', { name: 'Итоги склада' })).toBeNull();
	expect(screen.queryByText('Контроллер')).toBeNull();
	expect(screen.queryByText('Плата тестовая')).toBeNull();
});

it('смена точки отменяет запоздалый ответ, просмотр не даёт кнопки отмены', async () => {
	const old = Promise.withResolvers<StockReport>();
	api.stockReport.mockReturnValueOnce(old.promise).mockResolvedValueOnce({
		...data,
		items: [{ ...row, item_name: 'Матрица', can_reverse: false }],
		open_returns: []
	});
	const { rerender } = render(StockReportView, { query });
	await rerender({ query: { point_id: 2 } });
	expect(await screen.findByRole('link', { name: 'Матрица' })).toBeVisible();
	old.resolve(data);
	await old.promise;
	expect(screen.queryByRole('link', { name: 'Плата тестовая' })).toBeNull();
	expect(screen.queryByRole('link', { name: 'Контроллер' })).toBeNull();
	expect(screen.queryByRole('button', { name: /Отменить/ })).toBeNull();
});

it('добавляет страницу без потери итогов и не повторяет позицию', async () => {
	const ui = userEvent.setup();
	api.stockReport.mockResolvedValueOnce({ ...data, total: 2 }).mockResolvedValueOnce({
		...data,
		total: 2,
		items: [{ ...row, id: 20, item_name: 'Разъём', deleted: true, can_reverse: false }]
	});
	render(StockReportView, { query });
	await ui.click(await screen.findByRole('button', { name: /Показать ещё/ }));
	expect(await screen.findByText('Разъём')).toBeVisible();
	expect(screen.queryByRole('link', { name: 'Разъём' })).toBeNull();
	expect(screen.getByRole('link', { name: 'Плата тестовая' })).toBeVisible();
	expect(api.stockReport).toHaveBeenLastCalledWith(
		{ ...query, offset: 1, limit: 100 },
		expect.any(AbortSignal)
	);
	expect(screen.queryByRole('button', { name: /Показать ещё/ })).toBeNull();
});
