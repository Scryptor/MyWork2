import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { getOrder, listOrders } from '#lib/api/orders.js';
import { item, order } from '#lib/app/fixtures.test-helper.js';
import { emitOrderChanged, emitOrderPaid } from '#lib/orders/events.js';
import ClientOrders from './ClientOrders.svelte';

vi.mock('#lib/api/orders.js', () => ({ listOrders: vi.fn(), getOrder: vi.fn() }));

beforeEach(() => {
	vi.mocked(listOrders).mockReset();
	vi.mocked(getOrder)
		.mockReset()
		.mockImplementation(async (id) => order(id, { client_id: 9 }));
});

it('показывает три последних заказа, по запросу раскрывает остальные и сохраняет переход к заказу', async () => {
	const items = [8, 7, 6, 5].map((id) => item(id, { client_id: 9 }));
	vi.mocked(listOrders).mockResolvedValueOnce({ items, total: items.length });
	const onopen = vi.fn();
	render(ClientOrders, { clientId: 9, onopen });
	const panel = within(screen.getByRole('region', { name: 'Заказы клиента' }));
	const list = within(await panel.findByRole('list', { name: 'Заказы клиента' }));
	expect(panel.getByText('4')).toBeVisible();
	expect(list.getAllByRole('listitem')).toHaveLength(3);
	expect(list.queryByRole('button', { name: /^№ 5/ })).toBeNull();

	const toggle = panel.getByRole('button', { name: 'Показать ещё (1)', expanded: false });
	await userEvent.click(toggle);
	expect(toggle).toHaveAttribute('aria-expanded', 'true');
	expect(list.getAllByRole('listitem')).toHaveLength(4);
	const older = list.getByRole('button', { name: /^№ 5/, expanded: false });
	await userEvent.click(older);
	expect(onopen).not.toHaveBeenCalled();
	expect(older).toHaveAttribute('aria-expanded', 'true');
	await userEvent.click(list.getByRole('button', { name: 'Открыть заказ' }));
	expect(onopen).toHaveBeenCalledWith(5);
	await userEvent.click(toggle);
	expect(list.getAllByRole('listitem')).toHaveLength(3);
	await userEvent.click(toggle);
	expect(list.getByRole('button', { name: /^№ 5/ })).toHaveAttribute('aria-expanded', 'false');
});

it('показывает полное число заказов и сворачивает список при смене клиента', async () => {
	const page = (clientId: number) => ({
		items: [4, 3, 2, 1].map((i) => item(clientId * 10 + i, { client_id: clientId })),
		total: 51
	});
	vi.mocked(listOrders).mockResolvedValueOnce(page(9)).mockResolvedValueOnce(page(10));
	const onopen = vi.fn();
	const { rerender } = render(ClientOrders, { clientId: 9, onopen });
	await screen.findByRole('button', { name: /^№ 94/ });
	expect(screen.getByText('51')).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: /^Показать/, expanded: false }));
	expect(screen.getByRole('link', { name: 'все' })).toHaveAttribute(
		'href',
		'/orders?client=9&chips=all'
	);
	await rerender({ clientId: 10, onopen });
	await screen.findByRole('button', { name: /^№ 104/ });
	expect(screen.getAllByRole('listitem')).toHaveLength(3);
	expect(screen.getByRole('button', { name: /^Показать/, expanded: false })).toBeVisible();
});

it('раскрывает одну строку с клавиатуры и не загружает другие заказы', async () => {
	const rows = [7, 6].map((id) => item(id, { client_id: 9 }));
	vi.mocked(listOrders).mockResolvedValueOnce({ items: rows, total: 2 });
	const done = 'Заменён разъём питания';
	vi.mocked(getOrder).mockResolvedValueOnce(
		order(7, {
			client_id: 9,
			work_done: done,
			warranty: '60 дней',
			device_password: 'secret-test',
			internal_comment: 'Служебное'
		})
	);
	const onopen = vi.fn();
	render(ClientOrders, { clientId: 9, onopen });
	const row = await screen.findByRole('button', { name: /^№ 7/, expanded: false });
	const user = userEvent.setup();
	await user.tab();
	expect(row).toHaveFocus();
	const preview = await screen.findByRole('group', { name: 'Сводка заказа № 7' });
	expect(preview).toHaveTextContent('Не включается');
	expect(row).toHaveAttribute('aria-expanded', 'false');
	expect(getOrder).not.toHaveBeenCalled();
	await user.keyboard('{Enter}');
	expect(await screen.findByText(done)).toBeVisible();
	await waitFor(() => expect(preview).not.toBeInTheDocument());
	expect(document.getElementById(row.getAttribute('aria-controls')!)).toContainElement(
		screen.getByText('60 дней')
	);
	expect(screen.queryByText(/secret-test|Служебное/)).toBeNull();
	expect(getOrder).toHaveBeenCalledTimes(1);
	expect(onopen).not.toHaveBeenCalled();
	await user.keyboard(' ');
	expect(row).toHaveAttribute('aria-expanded', 'false');
	expect(screen.queryByText(done)).toBeNull();
	await user.click(row);
	await user.click(screen.getByRole('button', { name: /^№ 6/ }));
	expect(screen.getByRole('button', { expanded: true })).toHaveAccessibleName(/^№ 6/);
	expect(row).toHaveAttribute('aria-expanded', 'false');
});

it('игнорирует запоздалый ответ другого заказа и позволяет повторить загрузку работ', async () => {
	const rows = [7, 6].map((id) => item(id, { client_id: 9 }));
	vi.mocked(listOrders).mockResolvedValueOnce({ items: rows, total: 2 });
	const first = Promise.withResolvers<ReturnType<typeof order>>();
	vi.mocked(getOrder)
		.mockReturnValueOnce(first.promise)
		.mockRejectedValueOnce(new Error('ошибка'))
		.mockResolvedValueOnce(order(6, { client_id: 9, work_done: 'Замена экрана' }));
	render(ClientOrders, { clientId: 9, onopen: vi.fn() });
	await userEvent.click(await screen.findByRole('button', { name: /^№ 7/ }));
	await userEvent.click(screen.getByRole('button', { name: /^№ 6/ }));
	expect(vi.mocked(getOrder).mock.calls[0]![1]?.aborted).toBe(true);
	const retry = await screen.findByRole('button', { name: 'Повторить' });
	expect(screen.getByText('Не включается')).toBeVisible();
	expect(screen.getByRole('button', { name: 'Открыть заказ' })).toBeEnabled();
	await userEvent.click(retry);
	expect(await screen.findByText('Замена экрана')).toBeVisible();
	first.resolve(order(7, { client_id: 9, work_done: 'Другой ремонт' }));
	await first.promise;
	expect(screen.queryByText('Другой ремонт')).toBeNull();
	expect(screen.getByText('Замена экрана')).toBeVisible();
});

it('после удаления в панели перечитывает список заказов клиента', async () => {
	vi.mocked(listOrders)
		.mockResolvedValueOnce({ items: [item(7, { client_id: 9 })], total: 1 })
		.mockResolvedValueOnce({ items: [], total: 0 });
	render(ClientOrders, { clientId: 9, onopen: vi.fn() });
	const row = await screen.findByRole('button', { name: /^№ 7/ });
	emitOrderChanged(order(7, { client_id: 9 }), 'deleted');
	await waitFor(() => expect(row).not.toBeInTheDocument());
});

it('после сохранения заказа обновляет работы и сохраняет последнюю предоплату', async () => {
	const row = item(7, { client_id: 9, prepayment: 10_000, paid: 10_000 });
	vi.mocked(listOrders).mockResolvedValueOnce({ items: [row], total: 1 });
	render(ClientOrders, { clientId: 9, onopen: vi.fn() });
	const trigger = await screen.findByRole('button', { name: /№ 7/ });
	await userEvent.click(trigger);
	expect(await screen.findByText('100 ₽')).toBeVisible();
	emitOrderPaid(7, { paid: 50_000, prepayment: 50_000 });
	emitOrderChanged(
		order(7, { client_id: 9, prepayment: 10_000, version: 2, work_done: 'Прочищен разъём' })
	);
	expect(await screen.findByText('500 ₽')).toBeVisible();
	expect(screen.getByText('Прочищен разъём')).toBeVisible();
});
