import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { ru } from '#lib/i18n/ru.js';
import StockHistory from './StockHistory.svelte';

const stockItemHistory = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/stock.js', () => ({ stockItemHistory }));

it('повтор загрузки истории показывает запись', async () => {
	const entry = {
		id: 1,
		at: '2026-11-24T10:00:00',
		user_name: 'Оператор',
		summary: 'Снято с полки'
	};
	stockItemHistory
		.mockRejectedValueOnce(new Error())
		.mockResolvedValueOnce({ items: [entry], total: 1 });
	render(StockHistory, { itemId: 7, version: 1 });
	expect(await screen.findByRole('alert')).toHaveTextContent(ru.stock.historyFailed);
	await userEvent.click(screen.getByRole('button', { name: ru.common.retry }));
	expect(await screen.findByText(entry.summary)).toBeVisible();
	expect(screen.queryByRole('alert')).toBeNull();
	expect(stockItemHistory).toHaveBeenCalledTimes(2);
});
