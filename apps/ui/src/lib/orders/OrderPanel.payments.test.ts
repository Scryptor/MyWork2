import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Order } from '$api/Order';
import { client, order } from '#lib/app/fixtures.test-helper.js';
import { onOrderPaid } from './events.js';
import { orderPanel } from './panel.svelte.js';
import { payment, sums } from './payments.test-helper.js';
import OrderPanel from './OrderPanel.svelte';

const { request } = vi.hoisted(() => ({ request: vi.fn() }));
vi.mock('#lib/api/client.js', async (original) => ({
	...(await original<typeof import('#lib/api/client.js')>()),
	request
}));
vi.mock('$app/navigation', () => ({ beforeNavigate: vi.fn(), goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));
vi.mock('#lib/app/context.svelte.js', async () => {
	const { STATUSES, user } = await import('#lib/app/fixtures.test-helper.js');
	return {
		app: {
			can: () => true,
			settings: { issue_required: [], default_warranty: '' },
			points: [],
			activePoints: [],
			statuses: STATUSES,
			statusById: (id: number) => STATUSES.find((s) => s.id === id),
			me: user()
		}
	};
});

beforeEach(() => {
	request.mockReset();
});
afterEach(() => orderPanel.reset());

function mockPanelReads(
	firstPayments: Promise<ReturnType<typeof sums>> | ReturnType<typeof sums>,
	second?: Promise<Order>
) {
	request.mockImplementation(async (method: string, path: string) => {
		if (method !== 'GET') throw new Error('unexpected write');
		if (path === '/orders/7') return order(7);
		if (path === '/orders/8') return second;
		if (path === '/orders/7/payments') return firstPayments;
		if (path === '/orders/8/payments') return sums();
		if (path.endsWith('/history')) return { items: [], total: 0 };
		if (path.endsWith('/parts')) return { parts: [], total: 0 };
		if (path.startsWith('/clients/')) return client(Number(path.split('/').pop()));
		return [];
	});
}

it.each([
	['Принять оплату…', 'dialog', 'Оплата по заказу № 7'],
	['Удалить платёж', 'alertdialog', 'Удалить платёж']
] as const)(
	'moving to another order closes «%s» while the next record loads',
	async (action, role, name) => {
		let answer!: (o: Order) => void;
		const second = new Promise<Order>((resolve) => {
			answer = resolve;
		});
		mockPanelReads(sums(payment), second);
		render(OrderPanel, {}, { wrapper: Tooltip.Provider });
		await orderPanel.open(7);
		await userEvent.click(await screen.findByRole('button', { name: action }));
		const dialog = screen.getByRole(role, { name });
		if (role === 'dialog')
			await userEvent.type(screen.getByRole('textbox', { name: /Сумма/ }), '123');
		await orderPanel.open(8);
		await tick();
		expect(dialog).not.toBeInTheDocument();
		answer(order(8));
		await waitFor(() =>
			expect(screen.getByRole('region', { name: 'Платежи' })).toHaveTextContent('Платежей нет')
		);
		expect(screen.queryByRole('alertdialog')).toBeNull();
		await userEvent.click(screen.getByRole('button', { name: 'Принять оплату…' }));
		expect(screen.getByRole('dialog', { name: 'Оплата по заказу № 8' })).toBeInTheDocument();
		expect(screen.getByRole('textbox', { name: /Сумма/ })).toHaveValue('');
		expect(request.mock.calls.every(([method]) => method === 'GET')).toBe(true);
	}
);

it('a payment list arriving after leaving the app does not update the next session', async () => {
	let answer!: (result: ReturnType<typeof sums>) => void;
	const pending = new Promise<ReturnType<typeof sums>>((resolve) => {
		answer = resolve;
	});
	mockPanelReads(pending);
	const listener = vi.fn();
	const stop = onOrderPaid(listener);
	try {
		const { unmount } = render(OrderPanel, {}, { wrapper: Tooltip.Provider });
		await orderPanel.open(7);
		await screen.findByRole('region', { name: 'Платежи' });
		unmount();
		answer(sums(payment));
		await pending;
		await tick();
		expect(listener).not.toHaveBeenCalled();
	} finally {
		stop();
	}
});
