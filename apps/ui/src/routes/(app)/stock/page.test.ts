import { fireEvent, render, screen, within, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
import {
	getStockItem,
	listStock,
	restoreStockItem,
	transferStock,
	updateStockItem
} from '#lib/api/stock.js';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { data } from '#lib/stock/categories.test-helper.js';
import { access, offer, offers, live } from '#lib/stock/catalog/offers.test-helper.js';
import { stockItem, rack, place } from '#lib/stock/places.test-helper.js';
import Page from './+page.svelte';

const goto = vi.hoisted(() => vi.fn());
vi.mock('$app/state', async () => {
	const { SvelteURL } = await import('svelte/reactivity');
	const url = new SvelteURL('http://localhost/stock');
	goto.mockImplementation(async (target: string) => {
		url.href = new URL(target, url).href;
	});
	return { page: { url }, navigating: { to: null } };
});
vi.mock('$app/navigation', () => ({
	goto,
	beforeNavigate: vi.fn(),
	afterNavigate: vi.fn()
}));
vi.mock('#lib/api/order-events.js', () => ({ watchListChanges: () => () => {} }));
vi.mock('#lib/api/import.js', () => ({ legacyStockState: async () => ({ available: false }) }));
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary: async () => [] }));
vi.mock('#lib/api/stock-catalog.js', () => ({
	stockSuppliers: async () => ['Вектор'],
	listStockOffers: async () => offers(offer({ link: live }))
}));
vi.mock('#lib/api/stock.js', async (original) => ({
	...(await original<typeof import('#lib/api/stock.js')>()),
	restoreStockItem: vi.fn(),
	stockSummary: async () => ({ restock: 0 }),
	transferStock: vi.fn(),
	updateStockItem: vi.fn(),
	listStock: vi.fn(async () => ({
		items: [stockItem({ places: [place('A-1', 3, 1, 1, 1)] })],
		total: 1
	})),
	stockCategories: async () => data,
	listStockRacks: async () => [rack(1, 'A', 1, 1)],
	getStockItem: vi.fn(async (id: number) =>
		stockItem({ id, category_id: 1, display_name: 'Позиция ' + id })
	),
	stockItemHistory: async () => ({ items: [] }),
	stockOriginalText: async () => ({ name: null, note: null }),
	listStockPhotos: async () => []
}));

afterEach(async () => {
	vi.restoreAllMocks();
	toast.clear();
	await goto('/stock');
});

async function openMenu(panelOpen = false) {
	vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(400);
	vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
	Element.prototype.scrollIntoView ??= () => {};
	render(Page, {}, { wrapper: Tooltip.Provider });
	await fireEvent.contextMenu(await within(screen.getByRole('grid')).findByText('Дисплей iPhone'));
	if (!panelOpen) expect(screen.queryByRole('dialog')).toBeNull();
	const menu = menuRuntime.current;
	expect(menu).not.toBeNull();
	return menu!;
}

it('из списка открывает предложения именно этой позиции и действия чтения без права правки', async () => {
	access(['stock_view']);
	const menu = await openMenu();
	expect(menu.section).toBe('stock');
	expect(menu.items.map((item) => item.label)).not.toContain('Изменить остаток…');
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Предложения поставщиков')!
	);
	const panel = await screen.findByRole('dialog', { name: 'Позиция 7' });
	await waitFor(() =>
		expect(within(panel).getByRole('button', { name: 'Поставщики' })).toHaveAttribute(
			'aria-expanded',
			'true'
		)
	);
});

it('по команде изменения остатка открывает штатный диалог позиции', async () => {
	access(['stock_view', 'stock_edit']);
	const menu = await openMenu();
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Изменить остаток…')!
	);
	expect(await screen.findByRole('dialog', { name: 'Остаток по точке' })).toHaveTextContent(
		'Позиция 7'
	);
});

it.each([
	{ point: '1', first: 1, remaining: 0, expected: null },
	{ point: 'none', first: null, remaining: 0, expected: null },
	{ point: '1', first: 1, remaining: 1, expected: 'Центр' },
	{ point: '', first: 1, remaining: 0, expected: 'Склад' }
])(
	'перемещение учитывает точку «$point» и остаток $remaining после загрузки карточки',
	async ({ point, first, remaining, expected }) => {
		access(
			['stock_view', 'stock_edit'],
			POINTS.map((p) => ({ ...p, archived: false }))
		);
		const position = (n: number) =>
			stockItem({
				quantity: n + 3,
				unplaced: n + 3,
				balances: [
					{ service_point_id: 2, quantity: 3, unplaced: 3, restock_threshold: null },
					{ service_point_id: first, quantity: n, unplaced: n, restock_threshold: null }
				]
			});
		vi.mocked(listStock).mockResolvedValueOnce({ items: [position(2)], total: 1, place: null });
		const response = Promise.withResolvers<ReturnType<typeof stockItem>>();
		vi.mocked(getStockItem).mockReturnValueOnce(response.promise);
		await goto(point ? '/stock?point=' + point : '/stock');
		const menu = await openMenu();
		await menuRuntime.select(
			menu,
			menu.items.find((item) => item.label === 'Переместить…')!
		);
		response.resolve({ ...position(remaining), version: 2 });
		if (expected) {
			const dialog = await screen.findByRole('dialog', { name: 'Переместить между точками' });
			expect(within(dialog).getByRole('combobox', { name: 'Откуда' })).toHaveTextContent(expected);
		} else await expectCancelledTransfer();
	}
);

async function expectCancelledTransfer() {
	const transfer = () => screen.queryByRole('dialog', { name: 'Переместить между точками' });
	await waitFor(() => expect(transfer() || toast.items.length).toBeTruthy());
	expect(transfer()).toBeNull();
	expect(toast.items.some((item) => item.tone === 'danger' && /остаток/i.test(item.message))).toBe(
		true
	);
	expect(transferStock).not.toHaveBeenCalled();
}

it('отменяет перемещение, когда выбранная точка опустела за время сохранения правки', async () => {
	access(
		['stock_view', 'stock_edit'],
		POINTS.map((p) => ({ ...p, archived: false }))
	);
	const both = stockItem({
		balances: [
			{ service_point_id: 1, quantity: 2, unplaced: 2, restock_threshold: null },
			{ service_point_id: 2, quantity: 3, unplaced: 3, restock_threshold: null }
		]
	});
	vi.mocked(listStock).mockResolvedValueOnce({ items: [both], total: 1, place: null });
	vi.mocked(getStockItem).mockResolvedValueOnce(both);
	const save = Promise.withResolvers<ReturnType<typeof stockItem>>();
	vi.mocked(updateStockItem).mockReturnValueOnce(save.promise);
	await goto('/stock?point=1&item=7');
	const menu = await openMenu(true);
	await fireEvent.input(await screen.findByRole('textbox', { name: 'Примечание' }), {
		target: { value: 'Правка' }
	});
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Переместить…')!
	);
	await waitFor(() => expect(updateStockItem).toHaveBeenCalledWith(7, 1, { note: 'Правка' }));
	save.resolve({
		...both,
		version: 2,
		note: 'Правка',
		quantity: 3,
		unplaced: 3,
		balances: [both.balances[1]!]
	});
	await expectCancelledTransfer();
});

it('копирует описание без остатка и ячейки исходной позиции', async () => {
	access(['stock_view', 'stock_create']);
	const menu = await openMenu();
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Создать копию позиции…')!
	);
	const dialog = await screen.findByRole('dialog', { name: /Копия позиции/ });
	expect(dialog).toHaveTextContent('Арт. 7');
	expect(within(dialog).getByRole('textbox', { name: 'Модель' })).toHaveValue('iPhone 12');
	expect(within(dialog).getByRole('textbox', { name: 'Количество' })).toHaveValue('0');
});

it('если карточка ещё загружается, берёт для копии актуальное описание после загрузки', async () => {
	access(['stock_view', 'stock_create']);
	const response = Promise.withResolvers<Awaited<ReturnType<typeof getStockItem>>>();
	vi.mocked(getStockItem).mockReturnValueOnce(response.promise);
	await goto('/stock?item=7');
	const menu = await openMenu(true);
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Создать копию позиции…')!
	);
	response.resolve(stockItem({ model: 'Новая модель' }));
	const dialog = await screen.findByRole('dialog', { name: /Копия позиции/ });
	expect(within(dialog).getByRole('textbox', { name: 'Модель' })).toHaveValue('Новая модель');
});

it('показывает сведения об удалённой позиции отдельно от подтверждения восстановления', async () => {
	access(['stock_view', 'stock_delete']);
	await goto('/stock?view=deleted');
	const menu = await openMenu();
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Сведения о позиции')!
	);
	const dialog = await screen.findByRole('dialog', { name: 'Дисплей iPhone' });
	expect(dialog).toHaveTextContent('Арт. 7');
	expect(dialog).toHaveTextContent('5 шт.');
	expect(screen.queryByRole('alertdialog')).toBeNull();
	await goto('/stock');
	await goto('/stock?view=deleted');
	await screen.findByText('Дисплей iPhone', { selector: 'span' });
	expect(screen.queryByRole('dialog')).toBeNull();
});

it('на карте открывает ячейку позиции с сохранением списка в истории', async () => {
	access(['stock_view']);
	const menu = await openMenu();
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Показать на карте')!
	);
	expect(await screen.findByRole('dialog', { name: 'Ячейка A-1' })).toBeVisible();
	expect(goto).toHaveBeenLastCalledWith(
		expect.stringContaining('cell=1.1.1'),
		expect.objectContaining({ replace: false })
	);
});

it('удалённую позицию восстанавливает только после подтверждения её версии', async () => {
	access(['stock_view', 'stock_delete']);
	await goto('/stock?view=deleted');
	const menu = await openMenu();
	expect(menu.section).toBe('deleted');
	await menuRuntime.select(
		menu,
		menu.items.find((item) => item.label === 'Восстановить…')!
	);
	const dialog = await screen.findByRole('alertdialog');
	expect(dialog).toHaveTextContent('Дисплей iPhone');
	expect(restoreStockItem).not.toHaveBeenCalled();
	await userEvent.click(within(dialog).getByRole('button', { name: 'Восстановить позицию' }));
	expect(restoreStockItem).toHaveBeenCalledExactlyOnceWith(7, 1);
});

it('возвращает в справочник только из открытой в нём позиции', async () => {
	access(['stock_view']);
	render(Page, {}, { wrapper: Tooltip.Provider });
	const ui = userEvent.setup();
	await ui.click(await screen.findByRole('button', { name: 'Справочник' }));
	const item = async () =>
		ui.click(await screen.findByRole('button', { name: 'Открыть арт. 418' }));
	await item();
	const close = async (id: number) => {
		const panel = await screen.findByRole('dialog', { name: 'Позиция ' + id });
		await ui.click(within(panel).getByRole('button', { name: 'Закрыть' }));
	};
	await close(418);
	await item();
	await ui.click(await screen.findByRole('button', { name: 'Показать категорию на карте' }));
	await ui.click(await screen.findByRole('button', { name: /^A-1,/ }));
	await ui.click(await screen.findByRole('button', { name: /Дисплей iPhone/ }));
	await close(7);
	expect(screen.queryByRole('dialog', { name: 'Справочник наименований' })).toBeNull();
});
