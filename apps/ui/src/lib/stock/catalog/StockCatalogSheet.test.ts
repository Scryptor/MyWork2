import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeAll, beforeEach, expect, it, vi } from 'vitest';
import type { StockOffer } from '$api/StockOffer';
import type { StockOfferQuery } from '$api/StockOfferQuery';
import { ApiError } from '#lib/api/client.js';
import { stockItem } from '../places.test-helper.js';
import { access, invalid, live, offer, offers } from './offers.test-helper.js';
import StockCatalogSheet from './StockCatalogSheet.svelte';

vi.mock('$app/navigation', () => ({ afterNavigate: vi.fn() }));
vi.mock('$app/state', () => ({ navigating: { to: null } }));
const api = vi.hoisted(() => ({
	listStockOffers: vi.fn(),
	stockSuppliers: vi.fn(),
	updateStockOffer: vi.fn(),
	setStockOfferLink: vi.fn(),
	watchListChanges: vi.fn(),
	listStock: vi.fn(),
	getStockItem: vi.fn()
}));
vi.mock('#lib/api/stock-catalog.js', () => api);
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
function show(...items: StockOffer[]) {
	if (items.length) api.listStockOffers.mockResolvedValue(offers(...items));
	const callbacks = {
		onadd: vi.fn(),
		onimport: vi.fn(),
		onopenitem: vi.fn(),
		onclose: vi.fn(),
		onshowdeleted: vi.fn(),
		onchanged: vi.fn()
	};
	render(StockCatalogSheet, callbacks, { wrapper: Tooltip.Provider });
	return callbacks;
}
const button = (name: string | RegExp) => screen.getByRole('button', { name });
beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

// jsdom не размещает всплывающие списки. Проверяем текст внутри соответствующей роли.
const menu = async (name: string) => {
	await userEvent.click(await screen.findByRole('button', { name: /Действия.*Модуль/ }));
	const list = await screen.findByRole('menu', { hidden: true });
	await userEvent.click(within(list).getByText(name));
};
const search = () => screen.getByRole('searchbox', { name: /Поиск/ });
const alert = async () => within(await screen.findByRole('alertdialog'));
beforeEach(() => {
	vi.resetAllMocks();
	access();
	api.watchListChanges.mockReturnValue(() => {});
	api.stockSuppliers.mockResolvedValue(['Вектор', 'Спектр']);
});

it('По двум предложениям открывается арт. 418', async () => {
	access(['stock_view']);
	const p = show(
		offer({ link: live }),
		offer({ id: 41, supplier: 'Спектр', sku: 'A52-O', link: live, name: 'Дисплей A52 с рамкой' })
	);
	const buttons = await screen.findAllByRole('button', { name: 'Открыть арт. 418' });
	expect(buttons).toHaveLength(2);
	for (const action of buttons) await userEvent.click(action);
	expect(p.onopenitem.mock.calls).toEqual([[418], [418]]);
	expect(screen.getByText(/Вектор.*D-040/)).toBeVisible();
	expect(screen.getByText(/Спектр.*A52-O/)).toBeVisible();
	expect(screen.queryByRole('button', { name: /Действия/ })).toBeNull();
	expect(p.onadd).not.toHaveBeenCalled();
});

it.each([
	{ create: false, edit: false },
	{ create: true, edit: false },
	{ create: false, edit: true },
	{ create: true, edit: true }
])('права добавления $create и изменения $edit действуют раздельно', async ({ create, edit }) => {
	access([
		'stock_view',
		...(create ? ['stock_create' as const] : []),
		...(edit ? ['stock_edit' as const] : [])
	]);
	const row = offer();
	const p = show(row);
	await screen.findByText(row.name);
	const add = screen.queryByRole('button', { name: 'Добавить позицию' });
	expect(!!add).toBe(create);
	const load = screen.queryByRole('button', { name: 'Импорт' });
	expect(!!load).toBe(create || edit);
	if (load) {
		await userEvent.click(load);
		expect(p.onimport).toHaveBeenCalledTimes(1);
	}
	expect(!!screen.queryByRole('button', { name: 'Связать с позицией' })).toBe(edit);
	expect(!!screen.queryByRole('button', { name: /Действия/ })).toBe(edit);
	if (add) {
		await userEvent.click(add);
		expect(p.onadd).toHaveBeenCalledWith(row);
	}
});

it('недоступная связь не раскрывает артикул и не предлагает отвязку', async () => {
	show(offer({ link: { kind: 'unavailable' } }));
	expect(await screen.findByText('Связь недоступна')).toBeVisible();
	expect(screen.queryByRole('button', { name: /арт\.|Связать|Добавить позицию/ })).toBeNull();
	await userEvent.click(button(/Действия/));
	const list = await screen.findByRole('menu', { hidden: true });
	expect(list).toHaveTextContent('Изменить');
	expect(list).not.toHaveTextContent('Отвязать');
});

it('восстановление ведёт к удалённым только с правом удаления', async () => {
	access(['stock_view', 'stock_delete']);
	const p = show(offer({ link: { kind: 'deleted', id: 418 } }));
	await userEvent.click(await screen.findByRole('button', { name: /Удалённые.*418/ }));
	expect(p.onshowdeleted).toHaveBeenCalledWith(418);
});

it('страницы по 100, поиск и фильтр поставщика не пропадают при уведомлении', async () => {
	const first = Array.from({ length: 100 }, (_, id) =>
		offer({ id: id + 1, name: 'Модуль ' + (id + 1) })
	);
	api.listStockOffers.mockImplementation(async (q: StockOfferQuery) => {
		if (q.query) return offers(offer({ name: 'Результат' }));
		return {
			items: q.offset ? [offer({ id: 101, name: 'Следующая страница' })] : first,
			total: 101
		};
	});
	access(['stock_view']);
	show();
	await userEvent.click(await screen.findByRole('button', { name: 'Показать ещё' }));
	expect(await screen.findByText('Следующая страница')).toBeVisible();
	expect(api.listStockOffers.mock.calls[1]![0]).toMatchObject({ limit: 100, offset: 100 });
	await fireEvent.input(search(), { target: { value: 'A52' } });
	await screen.findByText('Результат');
	await userEvent.click(screen.getByRole('combobox', { name: 'Поставщик' }));
	await userEvent.click(await screen.findByText('Без поставщика', { selector: '[role="option"]' }));
	await waitFor(() =>
		expect(api.listStockOffers.mock.lastCall![0]).toMatchObject({
			supplier: '',
			query: 'A52',
			offset: 0,
			limit: 100
		})
	);
	api.listStockOffers.mockResolvedValue(offers(offer({ name: 'Новый результат' })));
	expect(api.watchListChanges.mock.calls[0]![0]).toBe('stock');
	api.watchListChanges.mock.calls[0]![1]();
	expect(await screen.findByText('Новый результат')).toBeVisible();
	expect(search()).toHaveValue('A52');
	expect(api.listStockOffers.mock.lastCall![0]).toMatchObject({ supplier: '', query: 'A52' });
});

it('Скрытое предложение можно вернуть', async () => {
	let row = offer({ hidden: true, link: live });
	api.listStockOffers.mockImplementation(async (q: StockOfferQuery) =>
		q.hidden === row.hidden ? offers(row) : offers()
	);
	api.updateStockOffer.mockImplementation(async () => {
		row = { ...row, hidden: false, version: 8 };
		return row;
	});
	const callbacks = show();
	await userEvent.click(screen.getByRole('combobox', { name: 'Связь' }));
	await userEvent.click(await screen.findByText('Скрытые', { selector: '[role="option"]' }));
	await menu('Вернуть');
	expect(api.updateStockOffer).not.toHaveBeenCalled();
	await userEvent.click((await alert()).getByRole('button', { name: 'Вернуть' }));
	expect(api.updateStockOffer).toHaveBeenCalledWith(40, 7, { hidden: false });
	expect(callbacks.onchanged).toHaveBeenCalledOnce();
	await waitFor(() => expect(screen.queryByText(row.name)).toBeNull());
	expect(api.setStockOfferLink).not.toHaveBeenCalled();
});

it('поиск при привязке видит активный склад целиком, отправляет две разные версии после подтверждения', async () => {
	const target = stockItem({ id: 418, version: 3, display_name: live.display_name });
	api.listStock.mockResolvedValue({ items: [target], total: 1, place: null });
	api.setStockOfferLink.mockResolvedValue(offer({ link: live, version: 8 }));
	show(offer());
	await userEvent.click(await screen.findByRole('button', { name: 'Связать с позицией' }));
	const dlg = within(await screen.findByRole('dialog', { name: 'Связать с позицией' }));
	await userEvent.type(dlg.getByRole('searchbox'), '418');
	await waitFor(() =>
		expect(api.listStock.mock.lastCall![0]).toMatchObject({
			query: '418',
			as_text: true,
			offset: 0
		})
	);
	expect(api.listStock.mock.lastCall![0]).not.toHaveProperty('service_point_id');
	await userEvent.click(await dlg.findByRole('button', { name: /арт\. 418/i }));
	expect(api.setStockOfferLink).not.toHaveBeenCalled();
	await userEvent.click((await alert()).getByRole('button', { name: 'Связать' }));
	expect(api.setStockOfferLink).toHaveBeenCalledWith(40, {
		version: 7,
		target: { id: 418, version: 3 }
	});
});

it('после 409 при неизменном имени видны смена бренда, модели и цвета до повторной привязки', async () => {
	const target = stockItem({
		id: 418,
		version: 3,
		name: 'Дисплей',
		display_name: 'Дисплей',
		brand: '',
		model: 'A52',
		color: 'Белый'
	});
	const fresh = { ...target, version: 4, brand: 'Samsung', model: 'A53', color: '' };
	api.listStock.mockResolvedValue({ items: [target], total: 1, place: null });
	api.getStockItem.mockResolvedValue(fresh);
	api.setStockOfferLink
		.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Артикул изменён', null))
		.mockResolvedValue(
			offer({ version: 8, link: { ...live, display_name: fresh.display_name, version: 4 } })
		);
	show(offer());
	await userEvent.click(await screen.findByRole('button', { name: 'Связать с позицией' }));
	const dlg = within(await screen.findByRole('dialog', { name: 'Связать с позицией' }));
	await userEvent.click(await dlg.findByRole('button', { name: /арт\. 418.*A52.*Белый/i }));
	const question = await alert();
	const confirm = question.getByRole('button', { name: 'Связать' });
	await userEvent.click(confirm);
	await question.findByText(/Данные изменились/);
	expect(api.setStockOfferLink).toHaveBeenCalledTimes(1);
	expect(api.setStockOfferLink).toHaveBeenCalledWith(40, {
		version: 7,
		target: { id: 418, version: 3 }
	});
	expect(question.getByText('Модель позиции · A52 → A53')).toBeVisible();
	expect(question.getByText('Бренд позиции · — → Samsung')).toBeVisible();
	expect(question.getByText('Цвет позиции · Белый → —')).toBeVisible();
	expect(question.getByText('Дисплей')).toBeVisible();
	expect(question.getByText(/Samsung · A53 · 2\s500/)).toBeVisible();
	await userEvent.click(confirm);
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
	expect(api.setStockOfferLink).toHaveBeenCalledTimes(2);
	expect(api.setStockOfferLink).toHaveBeenLastCalledWith(40, {
		version: 7,
		target: { id: 418, version: 4 }
	});
});

it('редактирование после 409 показывает отличия, сохраняет свой текст и меняет только выбранное', async () => {
	const old = offer();
	const fresh = offer({ version: 8, price: 223000, color: 'Голубой' });
	api.updateStockOffer
		.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Изменено', null))
		.mockResolvedValue({ ...fresh, version: 9, name: 'Моё имя' });
	show(old);
	await menu('Изменить');
	const field = await screen.findByRole('textbox', { name: 'Наименование' });
	await fireEvent.input(field, { target: { value: 'Моё имя' } });
	api.listStockOffers.mockResolvedValue(offers(fresh));
	api.watchListChanges.mock.calls[0]![1]();
	expect(field).toHaveValue('Моё имя');
	await userEvent.click(button('Сохранить'));
	expect(await screen.findByText(/Белый.*Голубой/)).toBeVisible();
	expect(api.updateStockOffer).toHaveBeenCalledTimes(1);
	expect(field).toHaveValue('Моё имя');
	await userEvent.click(button('Сохранить'));
	expect(api.updateStockOffer).toHaveBeenLastCalledWith(40, 8, { name: 'Моё имя' });
});

it('коллизия кода открывает совпадение со скрытым предложением и оставляет введённое', async () => {
	api.updateStockOffer.mockRejectedValue(
		invalid('sku', 'duplicate_hidden', 'Такое предложение уже есть')
	);
	show(offer());
	await menu('Изменить');
	const field = await screen.findByRole('textbox', { name: 'Артикул поставщика' });
	await fireEvent.input(field, { target: { value: '0012' } });
	api.listStockOffers.mockResolvedValue(
		offers(offer({ id: 41, sku: '0012', name: 'Скрытый модуль', hidden: true }))
	);
	await userEvent.click(button('Сохранить'));
	await userEvent.click(await screen.findByRole('button', { name: 'Открыть совпадение' }));
	expect(await screen.findByText('Скрытый модуль')).toBeVisible();
	expect(api.listStockOffers).toHaveBeenCalledWith(
		{ supplier: 'Вектор', query: '0012', hidden: true, limit: 2, offset: 0 },
		expect.any(AbortSignal)
	);
	expect(field).toHaveValue('0012');
});
it('при сохранении в карточке без подписки перечитывает предложения, сохраняя поиск и фильтры', async () => {
	const initial = offer();
	api.listStockOffers.mockResolvedValue(offers(initial));
	const { component, rerender } = render(
		StockCatalogSheet,
		{
			onadd: vi.fn(),
			onimport: vi.fn(),
			onopenitem: vi.fn(),
			onclose: vi.fn(),
			visible: true
		},
		{ wrapper: Tooltip.Provider }
	);
	await fireEvent.input(search(), { target: { value: 'A52' } });
	await userEvent.click(screen.getByRole('combobox', { name: 'Поставщик' }));
	await userEvent.click(await screen.findByText('Вектор', { selector: '[role="option"]' }));
	await screen.findByText(initial.name);
	await rerender({ visible: false });
	api.listStockOffers.mockResolvedValue(offers(offer({ version: 8, link: live })));
	component.refresh();
	await rerender({ visible: true });
	expect(await screen.findByRole('button', { name: 'Открыть арт. 418' })).toBeVisible();
	expect(search()).toHaveValue('A52');
	expect(api.listStockOffers.mock.lastCall![0]).toMatchObject({ supplier: 'Вектор', query: 'A52' });
});

it('Ctrl+Enter сохраняет правку предложения один раз и ждёт закрытия подтверждения отмены', async () => {
	api.updateStockOffer.mockResolvedValue(offer({ name: 'Другое имя' }));
	show(offer());
	await menu('Изменить');
	const field = await screen.findByRole('textbox', { name: 'Наименование' });
	await fireEvent.input(field, { target: { value: 'Другое имя' } });
	await userEvent.click(button('Отмена'));
	const confirm = await alert();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(api.updateStockOffer).not.toHaveBeenCalled();
	await userEvent.click(confirm.getByRole('button', { name: 'Отмена' }));
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(api.updateStockOffer).toHaveBeenCalledExactlyOnceWith(40, 7, { name: 'Другое имя' });
});
