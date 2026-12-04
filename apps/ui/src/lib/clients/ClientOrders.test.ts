import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { listOrders } from '#lib/api/orders.js';
import { item, order } from '#lib/app/fixtures.test-helper.js';
import { emitOrderChanged, emitOrderPaid } from '#lib/orders/events.js';
import ClientOrders from './ClientOrders.svelte';

vi.mock('#lib/api/orders.js', () => ({ listOrders: vi.fn() }));

it('keeps the latest prepayment in the client’s order brief after a delayed order save', async () => {
	const row = item(7, { client_id: 9, prepayment: 10_000, paid: 10_000 });
	vi.mocked(listOrders).mockResolvedValueOnce({ items: [row], total: 1 });
	render(ClientOrders, { clientId: 9, onopen: vi.fn() });
	const trigger = await screen.findByRole('button', { name: /№ 7/ });
	await userEvent.setup().tab();
	expect(trigger).toHaveFocus();
	expect(await screen.findByText('Предоплата: 100 ₽')).toBeInTheDocument();
	emitOrderPaid(7, { paid: 50_000, prepayment: 50_000 });
	emitOrderChanged(order(7, { client_id: 9, prepayment: 10_000, version: 2 }));
	expect(await screen.findByText('Предоплата: 500 ₽')).toBeInTheDocument();
});
