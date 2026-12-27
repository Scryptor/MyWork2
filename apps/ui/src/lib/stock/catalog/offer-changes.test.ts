// @vitest-environment node
import { beforeEach, expect, it, vi } from 'vitest';
import { offer, offers } from './offers.test-helper.js';
import { matchingOffer, reloadOffer } from './offer-changes.js';

const api = vi.hoisted(() => ({ listStockOffers: vi.fn() }));
vi.mock('#lib/api/stock-catalog.js', () => api);
beforeEach(() => vi.resetAllMocks());

it('при коллизии имени не выбирает строку с таким же кодом', async () => {
	const target = offer({ id: 71, name: 'Ёлка на склад', sku: '' });
	api.listStockOffers.mockResolvedValue(offers(offer({ sku: 'елка на Склад' }), target));
	expect(
		await matchingOffer(offer({ name: 'елка на Склад', sku: '' }), new AbortController().signal)
	).toEqual(target);
});

it('после конфликта проверяет ID, даже если код перешёл к другому предложению', async () => {
	const target = offer({
		name: 'Новый модуль',
		supplier: 'Другой',
		sku: 'A-1',
		hidden: true,
		version: 8
	});
	api.listStockOffers
		.mockResolvedValueOnce(offers(offer({ id: 12 })))
		.mockResolvedValueOnce(offers())
		.mockResolvedValueOnce(offers())
		.mockResolvedValueOnce(offers(target));
	expect(await reloadOffer(offer(), new AbortController().signal)).toEqual(target);
});

it('остановка поиска не запрашивает следующую страницу', async () => {
	const controller = new AbortController();
	api.listStockOffers.mockImplementation(async () => {
		controller.abort();
		return offers();
	});
	await expect(reloadOffer(offer(), controller.signal)).rejects.toMatchObject({
		name: 'AbortError'
	});
	expect(api.listStockOffers).toHaveBeenCalledOnce();
});
