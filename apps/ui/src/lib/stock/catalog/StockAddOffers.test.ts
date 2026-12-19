import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { mount, unmount, tick } from 'svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import type { StockOfferPage } from '$api/StockOfferPage';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { copyStockDraft } from '../entry.js';
import { stockItem } from '../places.test-helper.js';
import Harness from '../StockAddDialogHarness.test-helper.svelte';
import StockNameLookup from './StockNameLookup.svelte';
import { access, invalid, live, offer, offers } from './offers.test-helper.js';

const api = vi.hoisted(() => ({
	listStockOffers: vi.fn(),
	createStockEntry: vi.fn(),
	listStockRacks: vi.fn(),
	stockDeviceValues: vi.fn(),
	listDictionary: vi.fn(),
	orderValues: vi.fn()
}));
vi.mock('#lib/api/stock-catalog.js', () => api);
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/api/catalogs.js', () => api);
vi.mock('#lib/api/orders.js', () => api);

beforeEach(() => {
	vi.resetAllMocks();
	access();
	for (const fn of [api.listStockRacks, api.stockDeviceValues, api.listDictionary, api.orderValues])
		fn.mockResolvedValue([]);
	api.listStockOffers.mockResolvedValue(offers(offer()));
	api.createStockEntry.mockResolvedValue({ id: 419 });
});
const name = () => screen.getByRole('combobox', { name: 'Наименование' });
const price = () => screen.getByRole('textbox', { name: 'Цена' });
const field = (name: string) => screen.getByRole('textbox', { name });
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const pick = () => screen.findByText('Модуль Galaxy A52 OLED');

it('Поздний ответ не подменяет подсказки', async () => {
	const ui = userEvent.setup();
	let finish!: (result: StockOfferPage) => void;
	api.listStockOffers.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
	render(Harness);
	await ui.type(name(), 'A5');
	await waitFor(() =>
		expect(api.listStockOffers).toHaveBeenCalledWith(
			{ query: 'A5', limit: 20, offset: 0 },
			expect.any(AbortSignal)
		)
	);
	const signal = api.listStockOffers.mock.calls[0]![1] as AbortSignal;
	await ui.keyboard('2');
	await pick();
	expect(signal.aborted).toBe(true);
	finish(offers(offer({ id: 70, name: 'Прежняя подсказка' })));
	await ui.keyboard('{Enter}');
	expect(name()).toHaveValue('Модуль Galaxy A52 OLED');
	expect(screen.queryByText('Прежняя подсказка')).toBeNull();
	expect(api.createStockEntry).not.toHaveBeenCalled();
	expect(button('Снять выбор')).toBeVisible();
});

it('сохраняет свои характеристики и цену, связывает только первую позицию серии', async () => {
	const ui = userEvent.setup();
	render(Harness);
	await ui.type(field('Модель'), 'Моя модель');
	await ui.click(price());
	await ui.keyboard('2200');
	await ui.type(name(), 'D-040');
	await ui.click(await pick());
	expect(name()).toHaveValue('Модуль Galaxy A52 OLED');
	expect(field('Модель')).toHaveValue('Моя модель');
	expect(screen.getByRole('combobox', { name: 'Бренд' })).toHaveValue('Samsung');
	expect(price()).toHaveValue('2\u202f200');
	await ui.click(button('Взять цену'));
	expect(price()).toHaveValue('2\u202f380');
	await ui.click(button('Сохранить и создать ещё'));
	await screen.findByText('Добавлена позиция · арт. 419');
	expect(api.createStockEntry.mock.calls[0]![0]).toMatchObject({
		offer: { id: 40, version: 7 },
		item: { name: 'Модуль Galaxy A52 OLED', model: 'Моя модель', price: 238000, quantity: 0 }
	});
	expect(screen.queryByText('Снять выбор')).toBeNull();
	expect(name()).toHaveFocus();
	await ui.keyboard('Рамка{Control>}{Enter}{/Control}');
	await waitFor(() => expect(api.createStockEntry).toHaveBeenCalledTimes(2));
	expect(api.createStockEntry.mock.calls[1]![0]).not.toHaveProperty('offer');
	expect(api.createStockEntry.mock.calls[1]![0].item.name).toBe('Рамка');
});

it('При конфликте связи сохраняется форма', async () => {
	const ui = userEvent.setup();
	api.createStockEntry.mockRejectedValueOnce(invalid('offer', 'stale', 'Предложение изменилось'));
	render(Harness, { offer: offer() });
	expect(name()).toHaveValue('Модуль Galaxy A52 OLED');
	expect(price()).toHaveValue('0');
	await ui.click(price());
	await ui.keyboard('2200');
	await ui.click(button('Добавить'));
	expect(await screen.findByText(/предложение изменилось/i)).toBeVisible();
	expect(price()).toHaveValue('2\u202f200');
	expect(api.createStockEntry).toHaveBeenCalledTimes(1);
	await ui.click(button('Снять выбор'));
	expect(name()).toHaveValue('Модуль Galaxy A52 OLED');
	expect(screen.queryByText(/предложение изменилось/i)).toBeNull();
	await ui.click(button('Добавить'));
	expect(api.createStockEntry.mock.calls[1]![0]).not.toHaveProperty('offer');
	expect(api.createStockEntry.mock.calls[1]![0].item.price).toBe(220000);
});

it('переход из подсказки к связанному артикулу требует подтверждения, отмена оставляет введённое', async () => {
	const ui = userEvent.setup();
	api.listStockOffers.mockResolvedValue(offers(offer({ link: live })));
	const onopenitem = vi.fn();
	render(Harness, { onopenitem });
	await ui.type(field('Примечание'), 'С рамкой');
	await ui.type(name(), 'A52');
	await ui.click(await pick());
	const alert = within(await screen.findByRole('alertdialog'));
	await ui.click(alert.getByRole('button', { name: 'Отмена' }));
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
	expect(field('Примечание')).toHaveValue('С рамкой');
	expect(name()).toHaveValue('A52');
	expect(onopenitem).not.toHaveBeenCalled();
	await ui.clear(name());
	await ui.type(name(), 'A52');
	await ui.click(await pick());
	await ui.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Открыть арт. 418' })
	);
	expect(onopenitem).toHaveBeenCalledWith(418);
	expect(api.createStockEntry).not.toHaveBeenCalled();
});

it('ручной ввод с открытыми подсказками не делает привязку по Ctrl+Enter', async () => {
	const ui = userEvent.setup();
	render(Harness);
	await ui.type(name(), 'A52');
	await pick();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	await waitFor(() => expect(api.createStockEntry).toHaveBeenCalledOnce());
	expect(api.createStockEntry.mock.calls[0]![0]).not.toHaveProperty('offer');
	expect(api.createStockEntry.mock.calls[0]![0].item.name).toBe('A52');
});

it('составное имя видно целиком вне placeholder, включая последний цвет', async () => {
	const seed = copyStockDraft(stockItem({ brand: 'Samsung', model: 'Galaxy A52', color: 'Белый' }));
	render(Harness, { seed, sourceId: 418 });
	expect(name()).toHaveAccessibleDescription(/Дисплей Телефон Samsung Galaxy A52 Белый/);
	const color = screen.getByRole('combobox', { name: 'Цвет' });
	await fireEvent.input(color, { target: { value: 'Чёрный' } });
	expect(name()).toHaveAccessibleDescription(/Дисплей Телефон Samsung Galaxy A52 Чёрный/);
});

it('при архивировании последней точки оставляет явный выбор без точки', async () => {
	const ui = userEvent.setup();
	render(Harness);
	await ui.type(field('Модель'), 'A52');
	access(
		undefined,
		POINTS.map((p) => ({ ...p, archived: true }))
	);
	await ui.click(button('Добавить'));
	expect(api.createStockEntry).not.toHaveBeenCalled();
	const point = screen.getByRole('combobox', { name: 'Точка' });
	expect(point).toHaveAttribute('aria-invalid', 'true');
	expect(point).toHaveFocus();
	await ui.keyboard('{Enter}');
	await ui.click(await screen.findByText('Точка не указана', { selector: '[role="option"]' }));
	await ui.click(button('Добавить'));
	expect(api.createStockEntry).toHaveBeenCalledWith(
		expect.objectContaining({ item: expect.objectContaining({ model: 'A52' }) })
	);
	expect(api.createStockEntry.mock.calls[0]![0].item).not.toHaveProperty('service_point_id');
});

it('ошибка без поля формы не остаётся невидимой', async () => {
	const ui = userEvent.setup();
	api.createStockEntry.mockRejectedValueOnce(
		invalid('request_key', 'duplicate', 'Запрос уже был использован')
	);
	render(Harness);
	await ui.type(field('Модель'), 'A52');
	await ui.click(button('Добавить'));
	expect(await screen.findByText(/запрос.*использован/i)).toBeVisible();
	expect(field('Модель')).toHaveValue('A52');
	expect(api.createStockEntry).toHaveBeenCalledOnce();
});

it('после «Продолжить вручную» новая строка снова даёт подсказки, после снятия выбора помогает стрелка', async () => {
	const ui = userEvent.setup();
	render(Harness);
	await ui.type(name(), 'Рамка');
	await ui.click(await screen.findByText('Продолжить вручную'));
	await ui.click(button('Сохранить и создать ещё'));
	await screen.findByText('Добавлена позиция · арт. 419');
	expect(api.createStockEntry.mock.calls[0]![0]).not.toHaveProperty('offer');
	expect(name()).toHaveFocus();
	await ui.keyboard('A52');
	await ui.click(await pick());
	expect(await screen.findByText(/Категория поставщика.*Модули/)).toBeVisible();
	await ui.click(button('Снять выбор'));
	expect(screen.queryByText('Продолжить вручную')).toBeNull();
	await ui.click(name());
	await ui.keyboard('{ArrowDown}');
	expect(await screen.findByText('Продолжить вручную')).toBeInTheDocument();
	await ui.clear(name());
	await waitFor(() => expect(screen.queryByText('Продолжить вручную')).toBeNull());
});

it('у заполненной копии выбор предложения не заменяет имя до отдельного согласия', async () => {
	const ui = userEvent.setup();
	const seed = copyStockDraft(stockItem({ name: 'Своё имя' }));
	render(Harness, { seed, sourceId: 418 });
	await ui.click(name());
	await ui.keyboard('{ArrowDown}');
	await ui.click(await pick());
	expect(name()).toHaveValue('Своё имя');
	await ui.click(button('Заменить поле «Наименование»'));
	expect(name()).toHaveValue('Модуль Galaxy A52 OLED');
});

it('ссылка на поле наименования очищается при закрытии формы', async () => {
	let ref: HTMLInputElement | null = null;
	const component = mount(StockNameLookup, {
		target: document.body,
		props: {
			get ref() {
				return ref;
			},
			set ref(node: HTMLInputElement | null) {
				ref = node;
			},
			form: copyStockDraft(stockItem({ name: 'Модуль' })),
			placeholder: '',
			priceInvalid: false,
			locked: false,
			selected: null,
			onselect: vi.fn(),
			onprice: vi.fn()
		}
	});
	try {
		await tick();
		expect(ref).toBe(name());
	} finally {
		await unmount(component);
	}
	expect(ref).toBeNull();
});
