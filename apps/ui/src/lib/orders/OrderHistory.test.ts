import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import type { AuditEntry } from '$api/AuditEntry';

const api = vi.hoisted(() => ({ orderHistory: vi.fn() }));
vi.mock('#lib/api/orders.js', () => api);

import Harness from './OrderHistoryHarness.test-helper.svelte';

const entry = (id: number, summary: string): AuditEntry => ({
	id,
	at: '2026-11-24T10:00:00',
	user_id: 1,
	user_name: 'Админ',
	action: 'order.part_added',
	order_id: 7,
	client_id: 3,
	stock_item_id: 5,
	summary,
	details: null
});

beforeEach(() => vi.clearAllMocks());

it('ошибка первой загрузки видна, даже если историю уже свернули', async () => {
	const read = Promise.withResolvers<never>();
	api.orderHistory.mockReturnValueOnce(read.promise);
	render(Harness);
	await userEvent.click(screen.getByRole('button', { name: 'История' }));
	read.reject(new Error());
	expect(await screen.findByText('Историю не удалось загрузить')).toBeVisible();
});

it('история открыта сразу и обновляется даже в свёрнутом виде', async () => {
	api.orderHistory.mockResolvedValueOnce({ items: [entry(7, 'Принят в работу')], total: 1 });
	render(Harness);
	const toggle = screen.getByRole('button', { name: 'История' });
	expect(toggle).toHaveAttribute('aria-expanded', 'true');
	expect(await screen.findByText('Принят в работу')).toBeVisible();
	await userEvent.click(toggle);
	expect(screen.queryByRole('link', { name: 'Вся история' })).toBeNull();
	api.orderHistory.mockResolvedValueOnce({ items: [entry(8, 'Списали дисплей')], total: 1 });
	await userEvent.click(screen.getByRole('button', { name: 'part action' }));
	expect(toggle).toHaveAttribute('aria-expanded', 'false');
	await userEvent.click(toggle);
	expect(await screen.findByText('Списали дисплей')).toBeVisible();
	expect(screen.getByRole('link', { name: 'Вся история' })).toHaveAttribute('href', '/orders/7');
});

it('asks the journal again when a part action asks for it, though the version is the same', async () => {
	api.orderHistory.mockResolvedValueOnce({ items: [], total: 0 });
	render(Harness);
	await waitFor(() => expect(api.orderHistory).toHaveBeenCalledTimes(1));

	api.orderHistory.mockResolvedValueOnce({
		items: [entry(9, 'Списано со склада: Дисплей × 2')],
		total: 1
	});
	await userEvent.setup().click(screen.getByRole('button', { name: 'part action' }));
	expect(await screen.findByText('Списано со склада: Дисплей × 2')).toBeInTheDocument();
	expect(api.orderHistory).toHaveBeenCalledTimes(2);
});

it('после сбоя история загружается по кнопке «Повторить»', async () => {
	api.orderHistory
		.mockRejectedValueOnce(new Error())
		.mockResolvedValueOnce({ items: [entry(4, 'Принят в работу')], total: 1 });
	render(Harness);
	await screen.findByText('Историю не удалось загрузить');
	await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(await screen.findByText('Принят в работу')).toBeVisible();
	expect(screen.queryByText('Историю не удалось загрузить')).toBeNull();
	expect(api.orderHistory).toHaveBeenCalledTimes(2);
});
