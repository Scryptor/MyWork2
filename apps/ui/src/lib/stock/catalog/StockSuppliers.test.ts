import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { StockOfferQuery } from '$api/StockOfferQuery';
import type { StockOfferPage } from '$api/StockOfferPage';
import { ApiError } from '#lib/api/client.js';
import { createStockEditor, type StockEditor } from '../editor.svelte.js';
import { stockItem } from '../places.test-helper.js';
import { access, live, offer, offers } from './offers.test-helper.js';
import StockSuppliers from './StockSuppliers.svelte';

const api = vi.hoisted(() => ({
	listStockOffers: vi.fn(),
	setStockOfferLink: vi.fn(),
	watchListChanges: vi.fn(),
	getStockItem: vi.fn(),
	updateStockItem: vi.fn()
}));
vi.mock('#lib/api/stock-catalog.js', () => api);
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
const editors: StockEditor[] = [];
function props(id = 418) {
	const editor = createStockEditor(
		stockItem({ id, version: 3, display_name: 'Модуль Samsung Galaxy A52', price: 220000 }),
		{ api }
	);
	editors.push(editor);
	return { editor, saved: vi.fn((ed: StockEditor) => ed.flush()), oncatalog: vi.fn() };
}
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const question = async () => within(await screen.findByRole('alertdialog'));
beforeEach(() => {
	vi.resetAllMocks();
	access();
	api.watchListChanges.mockReturnValue(() => {});
	api.listStockOffers.mockResolvedValue(offers(offer({ link: live, hidden: true })));
});
afterEach(() => {
	for (const ed of editors.splice(0)) ed.dispose();
});

it('уведомление обновляет раскрытый блок со скрытыми предложениями, не стирает правку карточки', async () => {
	access(['stock_view']);
	const p = props();
	render(StockSuppliers, p, { wrapper: Tooltip.Provider });
	await userEvent.click(button('Поставщики'));
	expect(await screen.findByText('Модуль Galaxy A52 OLED')).toBeVisible();
	expect(screen.getByText(/Скрыто/)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Отвязать' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Связать предложение' })).toBeNull();
	expect(api.listStockOffers).toHaveBeenCalledWith(
		{ query: '', stock_item_id: 418, offset: 0, limit: 100 },
		expect.any(AbortSignal)
	);
	p.editor.autosave.edit('note', 'Моя правка');
	api.listStockOffers.mockResolvedValue(offers(offer({ link: live, name: 'Другое название' })));
	expect(api.watchListChanges.mock.calls[0]![0]).toBe('stock');
	api.watchListChanges.mock.calls[0]![1]();
	expect(await screen.findByText('Другое название')).toBeVisible();
	expect(p.editor.current.note).toBe('Моя правка');
	expect(button('Поставщики')).toHaveAttribute('aria-expanded', 'true');
	expect(p.editor.item.price).toBe(220000);
});

it('смена позиции отменяет загрузку предыдущей, поздний ответ игнорируется', async () => {
	let finish!: (page: StockOfferPage) => void;
	api.listStockOffers
		.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)))
		.mockResolvedValue(offers(offer({ name: 'Стекло', link: { ...live, id: 419 } })));
	const first = props();
	const { rerender } = render(StockSuppliers, first, { wrapper: Tooltip.Provider });
	const signal = api.listStockOffers.mock.calls[0]![1] as AbortSignal;
	await rerender(props(419));
	expect(signal.aborted).toBe(true);
	await userEvent.click(button('Поставщики'));
	expect(await screen.findByText('Стекло')).toBeVisible();
	finish(offers(offer({ link: live })));
	await Promise.resolve();
	expect(screen.queryByText('Модуль Galaxy A52 OLED')).toBeNull();
});

it('отвязка ждёт сохранения карточки, её версию не заменяет версией ответа', async () => {
	const p = props();
	api.setStockOfferLink.mockResolvedValue(offer({ version: 8, hidden: true }));
	let finish!: (ok: boolean) => void;
	p.saved.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
	render(StockSuppliers, p, { wrapper: Tooltip.Provider });
	await userEvent.click(button('Поставщики'));
	await userEvent.click(await screen.findByRole('button', { name: 'Отвязать' }));
	await waitFor(() => expect(p.saved).toHaveBeenCalledWith(p.editor));
	expect(screen.queryByRole('alertdialog')).toBeNull();
	finish(true);
	const q = await question();
	api.listStockOffers.mockResolvedValue(offers());
	await userEvent.click(q.getByRole('button', { name: 'Отвязать' }));
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
	expect(api.setStockOfferLink).toHaveBeenCalledWith(40, { version: 7, target: null });
	expect(p.editor.item.id).toBe(418);
	expect(p.editor.item.version).toBe(3);
	expect(p.editor.item.price).toBe(220000);
	expect(screen.queryByText('Модуль Galaxy A52 OLED')).toBeNull();
});

it('не отправляет привязку, если правки не сохранились', async () => {
	const p = props();
	p.saved.mockResolvedValue(false);
	render(StockSuppliers, p, { wrapper: Tooltip.Provider });
	await userEvent.click(button('Поставщики'));
	await userEvent.click(button('Связать предложение'));
	expect(p.saved).toHaveBeenCalledWith(p.editor);
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(api.setStockOfferLink).not.toHaveBeenCalled();
});

it('при 409 одна привязка, новая версия артикула требует второго подтверждения', async () => {
	const p = props();
	const fresh = stockItem({ id: 418, version: 4, display_name: 'Модуль с рамкой', price: 220000 });
	api.getStockItem.mockResolvedValue(fresh);
	api.listStockOffers.mockImplementation(async (q: StockOfferQuery) =>
		q.stock_item_id ? offers() : offers(offer())
	);
	api.setStockOfferLink
		.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Артикул изменён', null))
		.mockResolvedValue(offer({ version: 8, link: { ...live, version: 4 } }));
	render(StockSuppliers, p, { wrapper: Tooltip.Provider });
	await userEvent.click(button('Поставщики'));
	await userEvent.click(button('Связать предложение'));
	const dlg = within(await screen.findByRole('dialog', { name: 'Связать предложение' }));
	await userEvent.click(await dlg.findByRole('button', { name: /Модуль Galaxy A52 OLED/ }));
	const q = await question();
	const before = api.listStockOffers.mock.calls.length;
	await userEvent.click(q.getByRole('button', { name: 'Связать' }));
	await q.findByText(/Модуль Samsung Galaxy A52 → Модуль с рамкой/);
	expect(api.listStockOffers.mock.calls.length).toBeGreaterThan(before);
	expect(api.setStockOfferLink).toHaveBeenCalledTimes(1);
	expect(api.setStockOfferLink).toHaveBeenCalledWith(40, {
		version: 7,
		target: { id: 418, version: 3 }
	});
	await userEvent.click(q.getByRole('button', { name: 'Связать' }));
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
	expect(api.setStockOfferLink).toHaveBeenLastCalledWith(40, {
		version: 7,
		target: { id: 418, version: 4 }
	});
	expect(p.editor.item.version).toBe(4);
});
it('после правки в справочнике без подписки обновляет открытый блок и сохраняет редактор', async () => {
	const p = props();
	const { component } = render(StockSuppliers, p, { wrapper: Tooltip.Provider });
	await userEvent.click(button('Поставщики'));
	await screen.findByText('Модуль Galaxy A52 OLED');
	p.editor.autosave.edit('note', 'Моя правка');
	api.listStockOffers.mockResolvedValue(
		offers(offer({ link: live, version: 8, name: 'После правки в справочнике' }))
	);
	component.refresh();
	expect(await screen.findByText('После правки в справочнике')).toBeVisible();
	expect(p.editor.current.note).toBe('Моя правка');
	expect(button('Поставщики')).toHaveAttribute('aria-expanded', 'true');
});

it('событие соседнего рабочего места обновляет историю только при изменении состава связей, черновик остаётся', async () => {
	const p = { ...props(), onchanged: vi.fn() };
	render(StockSuppliers, p, { wrapper: Tooltip.Provider });
	await userEvent.click(button('Поставщики'));
	await screen.findByText('Модуль Galaxy A52 OLED');
	p.editor.autosave.edit('note', 'Правка на первом компьютере');
	const refresh = api.watchListChanges.mock.calls[0]![1];
	api.listStockOffers.mockResolvedValue(
		offers(offer({ link: live, version: 8, name: 'Изменённое имя' }))
	);
	refresh();
	await screen.findByText('Изменённое имя');
	expect(p.onchanged).not.toHaveBeenCalled();
	api.listStockOffers.mockResolvedValue(
		offers(offer({ id: 42, link: live, name: 'Другое предложение' }))
	);
	refresh();
	await screen.findByText('Другое предложение');
	expect(p.onchanged).toHaveBeenCalledTimes(1);
	api.listStockOffers.mockResolvedValue(offers());
	refresh();
	await screen.findByText('Нет предложений');
	expect(p.onchanged).toHaveBeenCalledTimes(2);
	expect(p.editor.current.note).toBe('Правка на первом компьютере');
	expect(api.watchListChanges).toHaveBeenCalledTimes(1);
});
