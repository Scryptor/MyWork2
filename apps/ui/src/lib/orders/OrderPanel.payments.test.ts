import type { AuditEntry } from '$api/AuditEntry';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { OrderWarrantyCase } from '$api/OrderWarrantyCase';
import type { Order } from '$api/Order';
import { client, order } from '#lib/app/fixtures.test-helper.js';
import { prefs } from '#lib/design/prefs.svelte.js';
import { onOrderPaid } from './events.js';
import { orderPanel } from './panel.svelte.js';
import { payment, sums } from './payments.test-helper.js';
import OrderPanel from './OrderPanel.svelte';

// У заказа одновременно есть подписки редактора, комментариев и гарантийных случаев.
const changes = vi.hoisted(() => new Map<string, Set<() => void>>());
vi.mock('#lib/api/order-events.js', () => ({
	watchListChanges(topic: string, refresh: () => void) {
		const listeners = changes.get(topic) ?? new Set<() => void>();
		listeners.add(refresh);
		changes.set(topic, listeners);
		return () => listeners.delete(refresh);
	}
}));

function notify(topic: string) {
	for (const refresh of changes.get(topic) ?? []) refresh();
}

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
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
	request.mockReset();
});
afterEach(() => {
	vi.unstubAllGlobals();
	orderPanel.reset();
});

function mockPanelReads(
	firstPayments: Promise<ReturnType<typeof sums>> | ReturnType<typeof sums>,
	second?: Promise<Order>,
	cases: () => Promise<OrderWarrantyCase[]> = async () => [],
	issued = false
) {
	request.mockImplementation(async (method: string, path: string) => {
		if (method !== 'GET') throw new Error('unexpected write');
		if (path === '/orders/7')
			return order(7, issued ? { status_id: 4, issued_at: '2026-11-18T12:00:00' } : {});
		if (path === '/orders/8') return second;
		if (path === '/orders/7/warranty-cases') return cases();
		if (path === '/orders/7/payments') return firstPayments;
		if (path === '/orders/8/payments') return sums();
		if (path.endsWith('/history')) return { items: [], total: 0 };
		if (path.endsWith('/parts')) return { parts: [], total: 0 };
		if (path.startsWith('/clients/')) return client(Number(path.split('/').pop()));
		return [];
	});
}

it('повтор загрузки заказа после ошибки не выполняет прошлую команду смены статуса', async () => {
	const read = Promise.withResolvers<Order>();
	mockPanelReads(sums(), read.promise);
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(8, { action: { kind: 'status', statusId: 3, version: 1 } });
	await waitFor(() => expect(request).toHaveBeenCalledWith('GET', '/orders/8', expect.anything()));
	read.reject(new Error('Нет связи'));
	const retry = await screen.findByRole('button', { name: 'Повторить' });
	expect(orderPanel.action).toBeNull();
	await orderPanel.open(8, { action: { kind: 'status', statusId: 3, version: 1 } });
	mockPanelReads(sums(), Promise.resolve(order(8)));
	await userEvent.click(retry);
	await screen.findByRole('textbox', { name: 'Неисправность' });
	expect(request.mock.calls.filter(([method]) => method === 'POST')).toEqual([]);
});

it.each([true, false])('предоплата ждёт собственное автосохранение, успех — %s', async (ok) => {
	const saving = Promise.withResolvers<Order>();
	mockPanelReads(sums());
	const reads = request.getMockImplementation()!;
	request.mockImplementation((method, path, options) => {
		if (method === 'PATCH' && path === '/orders/7') return saving.promise;
		if (method === 'POST' && path === '/orders/7/payments')
			return Promise.resolve({ ...sums(payment), order_version: 2 });
		return reads(method, path, options);
	});
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	const add = await screen.findByRole('button', { name: 'Внести предоплату…' });
	const dialog = { name: 'Предоплата по заказу № 7' };
	await fireEvent.input(screen.getByRole('textbox', { name: 'Неисправность' }), {
		target: { value: 'Греется' }
	});
	await userEvent.click(add);
	expect(screen.queryByRole('dialog', dialog)).toBeNull();
	expect(add).toBeDisabled();
	expect(request).toHaveBeenCalledWith('PATCH', '/orders/7', {
		query: { version: 1 },
		body: { malfunction: 'Греется' }
	});
	if (ok) saving.resolve(order(7, { version: 2, malfunction: 'Греется' }));
	else saving.reject(new Error('Нет связи'));
	const form = within(await screen.findByRole('dialog', dialog));
	await userEvent.type(form.getByRole('textbox', { name: /Сумма/ }), '1500');
	await userEvent.click(form.getByRole('button', { name: /^Принять/ }));
	await waitFor(() =>
		expect(request).toHaveBeenCalledWith('POST', '/orders/7/payments', {
			body: expect.objectContaining({
				expected_version: ok ? 2 : 1,
				expected_paid: 0,
				amount: 150000
			})
		})
	);
});

it.each([
	['Внести предоплату…', 'dialog', 'Предоплата по заказу № 7'],
	['Принять оплату…', 'dialog', 'Оплата по заказу № 7'],
	['Удалить платёж', 'alertdialog', 'Удалить платёж']
] as const)(
	'moving to another order closes «%s» while the next record loads',
	async (action, role, name) => {
		let answer!: (o: Order) => void;
		const second = new Promise<Order>((resolve) => {
			answer = resolve;
		});
		mockPanelReads(sums(payment), second, undefined, action === 'Принять оплату…');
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
			expect(screen.getByRole('region', { name: 'Деньги' })).toHaveTextContent('Предоплата 0 ₽')
		);
		expect(screen.queryByRole('alertdialog')).toBeNull();
		await userEvent.click(screen.getByRole('button', { name: 'Внести предоплату…' }));
		expect(screen.getByRole('dialog', { name: 'Предоплата по заказу № 8' })).toBeInTheDocument();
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
		await screen.findByRole('region', { name: 'Деньги' });
		unmount();
		answer(sums(payment));
		await pending;
		await tick();
		expect(listener).not.toHaveBeenCalled();
	} finally {
		stop();
	}
});

it('на телефоне кнопка камеры отличается от раскрытия фотографий', async () => {
	vi.stubGlobal('innerWidth', 390);
	const stop = prefs.init();
	try {
		mockPanelReads(sums());
		render(OrderPanel, {}, { wrapper: Tooltip.Provider });
		await orderPanel.open(7);
		await screen.findByRole('button', { name: 'Фото', expanded: false });
		expect(screen.getByRole('button', { name: 'Снять фото' })).toBeVisible();
	} finally {
		stop();
		vi.unstubAllGlobals();
	}
});

it('для сервиса объединены отметки, общий комментарий и отдельная отправка записи мастера', async () => {
	mockPanelReads(sums());
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	const service = within(await screen.findByRole('region', { name: 'Для сервиса' }));
	expect(service.getByRole('switch', { name: 'Позвонить' })).toBeEnabled();
	expect(service.getByRole('switch', { name: 'Заказать запчасть' })).toBeEnabled();
	expect(service.getByRole('textbox', { name: /только для сервиса/ })).toBeEnabled();
	const notes = within(service.getByRole('region', { name: 'Комментарии мастеров' }));
	const send = notes.getByRole('button', { name: 'Добавить запись' });
	expect(send).toBeDisabled();
	const draft = notes.getByRole('textbox', { name: 'Новая запись' });
	await userEvent.type(draft, 'Черновик');
	await userEvent.tab();
	expect(send).toBeEnabled();
	expect(request.mock.calls.every(([method]) => method === 'GET')).toBe(true);
	await userEvent.clear(draft);
});

it('после отмены пароля перечитывает отложенные изменения, включая оплату без смены версии', async () => {
	mockPanelReads(sums());
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	const money = await screen.findByRole('region', { name: 'Деньги' });
	await waitFor(() => expect(money).toHaveTextContent('Предоплата 0 ₽'));
	await userEvent.click(screen.getByRole('button', { name: 'Сведения об устройстве' }));
	await userEvent.click(screen.getByRole('button', { name: /Добавить пароль/ }));
	const dialog = await screen.findByRole('dialog', { name: 'Пароль устройства' });
	mockPanelReads(sums(payment));
	request.mockClear();
	notify('order');
	notify('order');
	await tick();
	expect(request.mock.calls.some(([, path]) => path === '/orders/7')).toBe(false);
	await userEvent.keyboard('{Escape}');
	await waitFor(() => expect(dialog).not.toBeInTheDocument());
	await waitFor(() => expect(money).toHaveTextContent('Иванов'));
	expect(screen.queryByRole('region', { name: 'Платежи' })).toBeNull();
	expect(money).toHaveTextContent('Предоплата 1 500 ₽');
	expect(money).not.toHaveTextContent('Без оценки');
	expect(request.mock.calls.filter(([, path]) => path === '/orders/7')).toHaveLength(1);
	expect(request.mock.calls.some(([, path]) => path.startsWith('/clients/'))).toBe(true);
	notify('stock');
	await waitFor(() =>
		expect(request.mock.calls.some(([, path]) => path === '/orders/7/parts')).toBe(true)
	);
});

const current: OrderWarrantyCase = {
	id: 77,
	order_id: null,
	warranty_state: null,
	at: '2026-12-11T00:00:00',
	complaint: 'Экран снова гаснет',
	active: true
};

it('показывает текущую жалобу отдельно и убирает её сразу при переходе к другому заказу', async () => {
	let answer!: (o: Order) => void;
	const second = new Promise<Order>((resolve) => {
		answer = resolve;
	});
	mockPanelReads(sums(), second, async () => [
		current,
		{ ...current, id: 76, complaint: 'Старая жалоба', active: false }
	]);
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	const block = await screen.findByRole('region', { name: 'Жалоба по гарантии' });
	expect(block).toHaveTextContent('11.12.2026');
	expect(block).toHaveTextContent(current.complaint);
	expect(block).not.toHaveTextContent('Старая жалоба');
	expect(screen.getByRole('textbox', { name: 'Неисправность' })).toHaveValue('Не включается');
	expect(screen.getByRole('link', { name: 'Все гарантийные случаи' })).toHaveAttribute(
		'href',
		'/orders/7#warranty-cases'
	);
	await orderPanel.open(8);
	await tick();
	expect(block).not.toBeInTheDocument();
	answer(order(8));
	await screen.findByRole('region', { name: 'Деньги' });
	expect(screen.queryByText(current.complaint)).toBeNull();
});

it('даёт повторить чтение гарантийных случаев, запоздалый ответ не попадает в соседний заказ', async () => {
	let answer!: (items: OrderWarrantyCase[]) => void;
	const late = new Promise<OrderWarrantyCase[]>((resolve) => {
		answer = resolve;
	});
	const cases = vi.fn().mockRejectedValueOnce(new Error()).mockReturnValue(late);
	mockPanelReads(sums(), Promise.resolve(order(8)), cases);
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	const region = within(await screen.findByRole('region', { name: 'Гарантийные случаи' }));
	await region.findByText('Не удалось загрузить гарантийные случаи');
	await userEvent.click(
		region.getByRole('button', { name: 'Повторить загрузку гарантийных случаев' })
	);
	await waitFor(() => expect(cases).toHaveBeenCalledTimes(2));
	await orderPanel.open(8);
	await waitFor(() =>
		expect(request.mock.calls.some(([, path]) => path === '/orders/8/warranty-cases')).toBe(true)
	);
	answer([current]);
	await late;
	await tick();
	expect(screen.queryByText(current.complaint)).toBeNull();
});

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

it('статусы и история в панели повторяют один запрос после сбоя', async () => {
	mockPanelReads(sums());
	const reads = request.getMockImplementation()!;
	const history = vi
		.fn()
		.mockRejectedValueOnce(new Error())
		.mockResolvedValue({ items: [entry(7, 'Списали дисплей')], total: 1 });
	request.mockImplementation((method, path, options) =>
		path === '/orders/7/history' ? history() : reads(method, path, options)
	);
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	const journal = within(await screen.findByRole('region', { name: 'История изменений' }));
	await journal.findByText('Историю не удалось загрузить');
	await userEvent.click(journal.getByRole('button', { name: 'Повторить загрузку истории' }));
	expect(await journal.findByText('Списали дисплей')).toBeVisible();
	expect(screen.queryByText('Историю не удалось загрузить')).toBeNull();
	expect(history).toHaveBeenCalledTimes(2);
});
