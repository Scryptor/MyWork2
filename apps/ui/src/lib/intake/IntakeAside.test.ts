import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { OrderPage } from '$api/OrderPage';
import { listOrders } from '#lib/api/orders.js';
import { app } from '#lib/app/context.svelte.js';
import { device, item, STATUSES } from '#lib/app/fixtures.test-helper.js';
import { listDevices } from '#lib/api/devices.js';
import { settlement } from '#lib/orders/payments.test-helper.js';
import IntakeAside from './IntakeAside.svelte';

vi.mock('#lib/api/orders.js', () => ({ listOrders: vi.fn() }));
vi.mock('#lib/api/devices.js', () => ({
	listDevices: vi.fn(async () => ({ items: [], total: 0 }))
}));

afterEach(() => {
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
	vi.mocked(listOrders).mockReset();
});

function showHistory(clientId: number | null) {
	return render(IntakeAside, {
		missing: [],
		wrong: [],
		clientId,
		serial: '',
		locked: false,
		onopen: vi.fn(),
		onreuse: vi.fn(),
		onpick: vi.fn(),
		needsSource: false,
		needsConfirmation: false
	});
}

it('открывает «Все устройства» только для выбранного клиента, даже если список пока пуст', async () => {
	vi.mocked(listOrders).mockResolvedValue({ items: [], total: 0 });
	const { rerender } = showHistory(null);
	const button = { name: /Все устройства/ };
	expect(screen.queryByRole('button', button)).toBeNull();
	await rerender({ clientId: 9 });
	await fireEvent.click(await screen.findByRole('button', button));
	const dialog = await screen.findByRole('dialog', { name: 'Все устройства' });
	expect(await within(dialog).findByText('У клиента пока нет устройств')).toBeVisible();
	await rerender({ clientId: null });
	expect(screen.queryByRole('button', button)).toBeNull();
	expect(screen.queryByRole('dialog')).toBeNull();
});

it('показывает совпавший S/N отдельно от IMEI без привязки к клиенту', async () => {
	vi.mocked(listDevices).mockResolvedValueOnce({
		items: [device({ serial: '12345', serial_kind: 'sn' })],
		total: 1
	});
	const { rerender } = showHistory(null);
	await rerender({ serial: '12345', serialKind: 'sn' });
	expect(
		await screen.findByRole('list', { name: 'Этот серийный номер уже был' })
	).toHaveTextContent('S/N 12345');
	expect(screen.queryByRole('button', { name: /Все устройства/ })).toBeNull();
});

it('без AbortSignal.any отменяет прежнюю историю при смене клиента и дозагрузку при закрытии', async () => {
	vi.stubGlobal('AbortSignal', Object.assign(class extends AbortSignal {}, { any: undefined }));
	const first = Promise.withResolvers<OrderPage>();
	const more = Promise.withResolvers<OrderPage>();
	const orders = vi.mocked(listOrders);
	orders
		.mockReturnValueOnce(first.promise)
		.mockResolvedValueOnce({ items: [item(8, { client_id: 10 })], total: 2 })
		.mockReturnValueOnce(more.promise);
	const { rerender, unmount } = showHistory(9);
	const original = orders.mock.calls[0]![1]!;
	expect(original.aborted).toBe(false);
	await rerender({ clientId: 10 });
	expect(original.aborted).toBe(true);
	expect(await screen.findByRole('button', { name: /^№ 8/ })).toBeVisible();
	first.resolve({ items: [item(7, { client_id: 9 })], total: 1 });
	await tick();
	expect(screen.queryByRole('button', { name: /^№ 7/ })).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Показать ещё' }));
	const [query, signal] = orders.mock.calls[2]!;
	expect(query).toMatchObject({ client_id: 10, limit: 5, offset: 1 });
	expect(signal?.aborted).toBe(false);
	unmount();
	expect(signal?.aborted).toBe(true);
});

it('после фокуса на прошлом заказе показывает мастера, полную неисправность, уступку и платежи', async () => {
	const status = STATUSES[0]!;
	vi.spyOn(app, 'statusById').mockReturnValue(status);
	const past = item(7, {
		client_id: 9,
		status_id: status.id,
		master: 'Иван',
		malfunction: 'Не включается\nНе заряжается',
		serial: 'Только в карточке',
		final_price: 350000,
		prepayment: 100000,
		paid: 300000,
		settlement: settlement('waived', { waiver: 50000 })
	});
	vi.mocked(listOrders).mockResolvedValue({ items: [past], total: 1 });
	showHistory(9);
	(await screen.findByRole('button', { name: /^№ 7/ })).focus();
	const preview = await screen.findByRole('group', { name: 'Сводка заказа № 7' });
	expect(preview).toHaveTextContent('Не включается Не заряжается');
	expect(preview).not.toHaveTextContent(past.serial);
	const summary = within(preview);
	expect(summary.getAllByText(status.name)).toHaveLength(1);
	for (const [label, value] of [
		['Мастер', 'Иван'],
		['Уступка', '500 ₽'],
		['Предоплата', '1 000 ₽'],
		['Оплачено', '3 000 ₽']
	] as const) {
		expect(summary.getByText(label).nextElementSibling).toHaveTextContent(value);
	}
});
