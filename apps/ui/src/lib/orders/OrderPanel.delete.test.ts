import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { Order } from '$api/Order';
import type { OrderPart } from '$api/OrderPart';
import type { Permission } from '$api/Permission';
import type { ServerInfo } from '$api/ServerInfo';
import { ApiError } from '#lib/api/client.js';
import { app } from '#lib/app/context.svelte.js';
import { client, order, STATUSES, user } from '#lib/app/fixtures.test-helper.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { inbox, startInbox } from '#lib/diagnostics/inbox.svelte.js';
import { emitOrderChanged, onOrderChanged } from './events.js';
import { orderPanel } from './panel.svelte.js';
import { payment, settlement, sums } from './payments.test-helper.js';
import OrderPanel from './OrderPanel.svelte';

const request = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/client.js', async (original) => ({
	...(await original<typeof import('#lib/api/client.js')>()),
	request
}));
vi.mock('$app/navigation', () => ({ beforeNavigate: vi.fn(), goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));

beforeEach(() => {
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
});
afterEach(() => {
	vi.unstubAllGlobals();
	orderPanel.reset();
	for (const item of toast.items) toast.dismiss(item.id);
	request.mockReset();
});

const part: OrderPart = {
	id: 3,
	stock_item_id: 5,
	service_point_id: null,
	item_exists: true,
	name: 'Разъём USB-C',
	price: 65_000,
	quantity: 1,
	sum: 65_000,
	added_by_name: 'Тестовый',
	added_at: '2026-11-24T10:00:00',
	legacy: false,
	places: []
};

async function setup(permissions: Permission[] = ['orders_delete'], data: Partial<Order> = {}) {
	app.set({
		server: {} as ServerInfo,
		me: user({ permissions }),
		statuses: STATUSES,
		points: [],
		settings: { issue_required: [], default_warranty: '' } as unknown as AppSettings
	});
	const server = {
		order: order(7, data),
		sums: sums(payment),
		parts: [part],
		remove: vi.fn(),
		save: vi.fn(),
		failedRead: ''
	};
	request.mockImplementation(async (method: string, path: string, options) => {
		if (path === '/diagnostics') return { items: [], total: 0, waiting: [] };
		if (method === 'DELETE') return server.remove(path, options);
		if (method === 'PATCH') return server.save(options.body);
		if (path === server.failedRead) throw new ApiError(0, 'network', 'Нет связи', null);
		if (path === '/orders/7') return server.order;
		if (path === '/orders/7/payments')
			return { ...server.sums, order_version: server.order.version };
		if (path === '/orders/7/parts') return { parts: server.parts, total: part.sum };
		if (path.endsWith('/history')) return { items: [], total: 0 };
		if (path.startsWith('/clients/')) return client(server.order.client_id);
		return [];
	});
	render(OrderPanel, {}, { wrapper: Tooltip.Provider });
	await orderPanel.open(7);
	await screen.findByRole('textbox', { name: 'Неисправность' });
	return server;
}

function expectReadOnly() {
	expect(screen.getByRole('textbox', { name: 'Неисправность' })).toBeDisabled();
	expect(screen.getByRole('radiogroup', { name: 'Статус' })).toHaveAttribute(
		'aria-disabled',
		'true'
	);
	expect(screen.getByRole('button', { name: /^Выдать(?: |$)/ })).toBeDisabled();
	expect(screen.queryByRole('button', { name: 'Добавить фото' })).toBeNull();
	expect(screen.queryByLabelText('Область для фото')).toBeNull();
	expect(screen.getByText('Заказ удалён. Изменить его нельзя.')).toBeVisible();
}

it('панель не предлагает повторять загрузку несуществующего заказа', async () => {
	await setup();
	request.mockImplementation(async (_method, path) => {
		if (path === '/orders/8') throw new ApiError(404, 'not_found', 'Запись не найдена', null);
		return [];
	});
	await orderPanel.open(8);
	expect(await screen.findByText('Заказ № 8 не найден')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Повторить' })).toBeNull();
});

it('показывает диагностику только для живого заказа с правом изменения и не закрывает панель при переходе', async () => {
	const server = await setup(['orders_edit']);
	const stop = startInbox();
	try {
		const action = { name: 'Диагностика ПК · заказ № 7' };
		await userEvent.click(await screen.findByRole('button', action));
		expect(inbox.view?.orderId).toBe(7);
		expect(orderPanel.id).toBe(7);
		inbox.close();
		server.order = {
			...server.order,
			deleted_at: '2026-12-01T10:00:00',
			version: server.order.version + 1
		};
		emitOrderChanged(server.order);
		await waitFor(() => expect(screen.queryByRole('button', action)).toBeNull());
	} finally {
		stop();
	}
});

it('удалённый заказ открывается только для чтения', async () => {
	await setup(['orders_edit', 'orders_delete'], { deleted_at: '2026-12-01T10:00:00' });
	await userEvent.click(screen.getByRole('button', { name: 'Фото' }));
	expectReadOnly();
});

it('закрывает правку, когда заказ удалил коллега', async () => {
	const server = await setup(['orders_edit', 'orders_delete']);
	expect(screen.getByRole('textbox', { name: 'Неисправность' })).toBeEnabled();
	expect(screen.getByRole('button', { name: /^Выдать(?: |$)/ })).toBeEnabled();
	await userEvent.click(screen.getByRole('button', { name: 'Фото' }));
	expect(screen.getByRole('button', { name: 'Добавить фото' })).toBeEnabled();
	server.order = {
		...server.order,
		deleted_at: '2026-12-01T10:00:00',
		version: server.order.version + 1
	};
	emitOrderChanged(server.order);
	await waitFor(expectReadOnly);
});

async function openDelete() {
	await userEvent.click(screen.getByRole('button', { name: 'Удалить' }));
	return within(await screen.findByRole('dialog', { name: 'Удалить заказ № 7?' }));
}

const confirmDelete = async (dialog: ReturnType<typeof within>) => {
	const button = dialog.getByRole('button', { name: 'Удалить заказ' });
	await waitFor(() => expect(button).toBeEnabled());
	await userEvent.click(button);
};

it.each([
	{ permissions: ['orders_edit'], data: {} },
	{ permissions: ['orders_delete'], data: { deleted_at: '2026-12-01T10:00:00' } },
	{ permissions: ['orders_delete'], data: { settlement: settlement('buyout') } }
] satisfies { permissions: Permission[]; data: Partial<Order> }[])(
	'скрывает удаление без права, для выкупа и удалённого заказа ($permissions, $data)',
	async ({ permissions, data }) => {
		await setup(permissions, data);
		expect(screen.queryByRole('button', { name: 'Удалить' })).toBeNull();
	}
);

it('показывает предоплату и списание без прав на кассу и склад, отмена сохраняет заказ', async () => {
	const server = await setup();
	const dialog = await openDelete();
	expect(dialog.getByText(/Тест Модель · Тестова Анна/)).toBeVisible();
	expect(dialog.getByText(/исчезнет из списков и отчётов/)).toBeVisible();
	expect(await dialog.findByText(/Предоплата 1 500 ₽/)).toBeVisible();
	expect(dialog.getByText(/Разъём USB-C \(1 шт\.\)/)).toBeVisible();
	await userEvent.click(dialog.getByRole('button', { name: 'Отмена' }));
	expect(server.remove).not.toHaveBeenCalled();
	expect(orderPanel.id).toBe(7);
});

it('дожидается сохранения, удаляет по сохранённой версии и оповещает списки', async () => {
	const server = await setup(['orders_edit', 'orders_delete']);
	server.save.mockImplementation(
		(patch) => (server.order = { ...server.order, ...patch, version: 2 })
	);
	const field = screen.getByRole('textbox', { name: 'Неисправность' });
	await userEvent.type(field, ' вечером');
	const dialog = await openDelete();
	expect(server.save).toHaveBeenCalledWith({ malfunction: 'Не включается вечером' });
	const listener = vi.fn();
	const stop = onOrderChanged(listener);
	try {
		await confirmDelete(dialog);
		await waitFor(() => expect(orderPanel.id).toBeNull());
		expect(server.remove).toHaveBeenCalledExactlyOnceWith('/orders/7', {
			query: { version: 2, expected_paid: 150_000, expected_part_ids: [3] }
		});
		expect(listener).toHaveBeenCalledWith(expect.objectContaining({ id: 7 }), 'deleted');
	} finally {
		stop();
	}
});

it('не даёт удалить заказ, если правка не сохранилась', async () => {
	const server = await setup(['orders_edit', 'orders_delete']);
	server.save.mockRejectedValue(new ApiError(0, 'network', 'Нет связи', null));
	await userEvent.type(screen.getByRole('textbox', { name: 'Неисправность' }), ' вечером');
	const dialog = await openDelete();
	expect(await dialog.findByRole('alert')).toHaveTextContent('Нет связи');
	expect(dialog.getByRole('button', { name: 'Удалить заказ' })).toBeDisabled();
	await userEvent.click(dialog.getByRole('button', { name: 'Отмена' }));
	expect(screen.getByRole('textbox', { name: 'Неисправность' })).toHaveValue(
		'Не включается вечером'
	);
	expect(server.remove).not.toHaveBeenCalled();
});

it.each(['payments', 'parts'])('ошибка чтения %s блокирует удаление', async (path) => {
	const server = await setup();
	server.failedRead = '/orders/7/' + path;
	const dialog = await openDelete();
	expect(await dialog.findByRole('alert')).toHaveTextContent('Нет связи');
	expect(dialog.getByRole('button', { name: 'Удалить заказ' })).toBeDisabled();
	expect(server.remove).not.toHaveBeenCalled();
});

it.each(['payments', 'parts'])(
	'изменение %s без смены версии требует новой проверки',
	async (path) => {
		const server = await setup();
		const dialog = await openDelete();
		await dialog.findByText(/Предоплата 1 500 ₽/);
		if (path === 'payments')
			server.sums = sums(payment, { ...payment, id: 9, stage: 'after_issue' });
		else server.parts = [];
		await confirmDelete(dialog);
		expect(await dialog.findByRole('alert')).toHaveTextContent(/изменил/);
		expect(dialog.getByRole('button', { name: 'Удалить заказ' })).toBeDisabled();
		expect(server.remove).not.toHaveBeenCalled();
	}
);

it('после конфликта не повторяет удаление по новой версии без подтверждения', async () => {
	const server = await setup();
	const dialog = await openDelete();
	server.remove.mockImplementationOnce(() => {
		server.order = { ...server.order, version: 2, model: 'Новая модель' };
		throw new ApiError(409, 'conflict', 'Конфликт', null);
	});
	await confirmDelete(dialog);
	expect(await dialog.findByRole('alert')).toHaveTextContent(/изменил/);
	expect(dialog.getByRole('button', { name: 'Удалить заказ' })).toBeDisabled();
	expect(server.remove).toHaveBeenCalledExactlyOnceWith('/orders/7', {
		query: { version: 1, expected_paid: 150_000, expected_part_ids: [3] }
	});
	await userEvent.click(dialog.getByRole('button', { name: 'Отмена' }));
	const next = await openDelete();
	expect(next.getByText(/Новая модель/)).toBeVisible();
	await confirmDelete(next);
	expect(server.remove).toHaveBeenLastCalledWith('/orders/7', {
		query: { version: 2, expected_paid: 150_000, expected_part_ids: [3] }
	});
});

it('при отказе сервера показывает причину и сохраняет заказ на экране', async () => {
	const server = await setup();
	server.remove.mockRejectedValue(new ApiError(403, 'forbidden', 'Недостаточно прав', null));
	const dialog = await openDelete();
	await confirmDelete(dialog);
	expect(await dialog.findByRole('alert')).toHaveTextContent('Недостаточно прав');
	expect(orderPanel.id).toBe(7);
});
