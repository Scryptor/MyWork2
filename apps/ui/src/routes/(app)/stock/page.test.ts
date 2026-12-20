import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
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
	listStock: async () => ({ items: [stockItem({ places: [place('A-1', 3, 1, 1, 1)] })], total: 1 }),
	stockCategories: async () => data,
	listStockRacks: async () => [rack(1, 'A', 1, 1)],
	getStockItem: async (id: number) =>
		stockItem({ id, category_id: 1, display_name: 'Позиция ' + id }),
	stockItemHistory: async () => ({ items: [] }),
	stockOriginalText: async () => ({ name: null, note: null }),
	listStockPhotos: async () => []
}));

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
