import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { StockPage } from '$api/StockPage';
import { stockItem, place } from '#lib/stock/places.test-helper.js';

const api = vi.hoisted(() => ({ listStock: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);
import CompatibleParts from './CompatibleParts.svelte';

it('подбор не показывает устаревшие остатки и снова раскрывается при смене модели', async () => {
	const ui = userEvent.setup();
	const first = Promise.withResolvers<StockPage>();
	const row = stockItem({ display_name: 'Экран', quantity: 2, places: [place('B-2-4', 2)] });
	const current = { items: [row], total: 1, place: null };
	api.listStock.mockReturnValueOnce(first.promise).mockResolvedValue(current);
	const { rerender } = render(CompatibleParts, { brand: ' Apple ', model: '12' });
	await waitFor(() => expect(api.listStock).toHaveBeenCalledTimes(1));
	await rerender({ model: ' 13 ' });
	const list = await screen.findByRole('list', { name: 'Совместимые запчасти' });
	expect(list).toHaveTextContent('Экран');
	expect(list).toHaveTextContent('B-2-4');
	expect(list).toHaveTextContent('2 шт.');
	expect(api.listStock.mock.calls.at(-1)?.[0]).toMatchObject({ model: '13', brand: 'Apple' });
	first.resolve({ items: [], total: 0, place: null });
	await ui.click(screen.getByRole('button', { name: /Совместимые запчасти/ }));
	expect(screen.queryByRole('list')).toBeNull();
	await rerender({ model: '14' });
	expect(await screen.findByRole('list')).toHaveTextContent('Экран');
});

it('при пустом бренде показывает бренд совпавшей модели вместо основной пары', async () => {
	const row = stockItem({
		display_name: 'Экран',
		brand: 'Кит',
		model: 'M2',
		compatibility: [{ brand: 'Лира', model: 'Z5 Max' }]
	});
	api.listStock.mockResolvedValue({ items: [row], total: 1, place: null });
	render(CompatibleParts, { brand: '', model: 'z5   MAX' });
	const list = await screen.findByRole('list');
	expect(list).toHaveTextContent('Лира Z5 Max');
	expect(list).not.toHaveTextContent('Кит');
});

it('не скрывает совпавшую короткую модель за длинной основной в наименовании', async () => {
	const row = stockItem({
		display_name: 'Экран Лира Z5 Plus',
		brand: 'Лира',
		model: 'Z5 Plus',
		compatibility: [{ brand: 'Лира', model: 'Z5' }]
	});
	api.listStock.mockResolvedValue({ items: [row], total: 1, place: null });
	render(CompatibleParts, { brand: '', model: 'Z5' });
	const list = await screen.findByRole('list');
	expect(list).toHaveTextContent(/Лира Z5 Plus\s*· Лира Z5/);
});
