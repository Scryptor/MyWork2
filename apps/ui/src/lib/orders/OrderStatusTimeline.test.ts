import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { AuditEntry } from '$api/AuditEntry';
import { ApiError } from '#lib/api/client.js';
import * as orders from '#lib/api/orders.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from './editor.svelte.js';
import { statusTimeline } from './history.js';
import OrderStatusTimeline from './OrderStatusTimeline.svelte';

const entry = (id: number, action: string, summary: string): AuditEntry => ({
	id,
	action,
	summary,
	at: '2026-11-17T10:24:01',
	order_id: 7,
	user_id: 3,
	user_name: 'Тестов',
	client_id: null,
	stock_item_id: null,
	details: null
});
const entries = [
	entry(7, 'order.warranty_case', 'Снова не включается'),
	entry(6, 'order.status_changed', 'Готов'),
	entry(5, 'order.status_changed', 'Готов'),
	entry(4, 'legacy.status', 'Диагностика'),
	entry(3, 'legacy.history', 'Комментарий')
];
const edit = /^Изменить дату и время/;
const button = (name: RegExp | string) => screen.getByRole('button', { name });
const openIntake = () => userEvent.click(button(/Изменить дату и время.*Принят/));
const save = () => button(/^Сохранить/);
const hours = () => screen.getByRole('textbox', { name: 'Часы' });

beforeEach(() => serverClock.sync('2026-11-18T12:15:00'));
afterEach(() => vi.restoreAllMocks());

function show(editable = true) {
	const o = order(7, { status_dates: [{ audit_id: 5, at: '2026-11-16T19:50:30' }] });
	const editor = createOrderEditor(o);
	const update = vi.spyOn(orders, 'updateOrder').mockResolvedValue({ ...o, version: 2 });
	render(
		OrderStatusTimeline,
		{ editor, editable, items: statusTimeline(entries, o) },
		{ wrapper: Tooltip.Provider }
	);
	return { editor, update };
}

it.each([true, false])(
	'своё автосохранение не мешает исправить дату статуса, ввод до открытия — %s',
	async (before) => {
		const old = order(7);
		const update = vi
			.spyOn(orders, 'updateOrder')
			.mockResolvedValueOnce({ ...old, version: 2, work_done: 'Ремонт' })
			.mockResolvedValueOnce({ ...old, version: 3 });
		const editor = createOrderEditor(old, { api: orders });
		render(
			OrderStatusTimeline,
			{ editor, editable: true, items: statusTimeline(entries, old) },
			{ wrapper: Tooltip.Provider }
		);
		if (before) editor.autosave.edit('work_done', 'Ремонт');
		await userEvent.click(button(/Изменить дату и время.*Диагностика/));
		if (!before) editor.autosave.edit('work_done', 'Ремонт');
		await userEvent.click(button('Сегодня'));
		await userEvent.click(save());
		expect(update).toHaveBeenNthCalledWith(1, 7, 1, { work_done: 'Ремонт' });
		expect(update).toHaveBeenNthCalledWith(2, 7, 2, {
			status_date: { audit_id: 4, at: '2026-11-18T10:24:01' }
		});
		expect(screen.queryByText(/Заказ изменился/)).toBeNull();
		expect(screen.queryByRole('textbox')).toBeNull();
	}
);

it('не прячет третью строку, когда коллега добавил новый статус', async () => {
	const old = order(7);
	const editor = createOrderEditor(old);
	const update = vi.spyOn(orders, 'updateOrder');
	const initial = entries.slice(1, 3);
	const timeline = render(
		OrderStatusTimeline,
		{ editor, editable: true, items: statusTimeline(initial, old), preview: 3 },
		{ wrapper: Tooltip.Provider }
	);
	await openIntake();
	await userEvent.click(button('Уменьшить часы'));
	const revised = { ...old, version: 2 };
	editor.receive(revised);
	await timeline.rerender({
		items: statusTimeline([entry(9, 'order.status_changed', 'Выдан'), ...initial], revised)
	});
	expect(hours()).toHaveValue('09');
	expect(button('Свернуть статусы')).toHaveAttribute('aria-expanded', 'true');
	await userEvent.click(save());
	expect(update).not.toHaveBeenCalled();
	expect(screen.getByText(/Заказ изменился/)).toBeVisible();
});

it('без права видны время и исполнитель, но нет карандашей', () => {
	show(false);
	expect(screen.getByText('19:50')).toBeVisible();
	expect(screen.getAllByText('Тестов')).toHaveLength(4);
	expect(screen.queryByRole('button', { name: edit })).toBeNull();
});

it('даёт изменить только выбранный из повторных статусов, оставляет жалобу и комментарий в покое', async () => {
	const { update } = show();
	expect(screen.getAllByRole('button', { name: edit })).toHaveLength(4);
	expect(screen.queryByText('Комментарий')).toBeNull();
	const rows = screen.getAllByRole('listitem');
	expect(within(rows[0]!).queryByRole('button')).toBeNull();
	await userEvent.click(within(rows[2]!).getByRole('button', { name: edit }));
	expect(hours()).toHaveValue('19');
	await userEvent.click(button('Уменьшить часы'));
	await userEvent.click(save());
	expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, {
		status_date: { audit_id: 5, at: '2026-11-16T18:50:00' }
	});
});

it('сохраняет переход из старой базы с его номером и секундами при смене дня', async () => {
	const { update } = show();
	await userEvent.click(button(/Изменить дату и время.*Диагностика/));
	await userEvent.click(button('Сегодня'));
	await userEvent.click(save());
	expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, {
		status_date: { audit_id: 4, at: '2026-11-18T10:24:01' }
	});
});

it('отмена, Escape и возврат к исходной минуте оставляют заказ без записи', async () => {
	const { update } = show();
	await openIntake();
	expect(hours()).toHaveFocus();
	await userEvent.keyboard('{ArrowUp}{Escape}');
	expect(button(/Изменить дату и время.*Принят/)).toHaveFocus();
	await openIntake();
	await userEvent.click(button('Увеличить минуты'));
	await userEvent.click(button(/^Отмена/));
	await openIntake();
	await userEvent.keyboard('{ArrowUp}{ArrowDown}{Enter}');
	expect(screen.queryByRole('textbox')).toBeNull();
	expect(update).not.toHaveBeenCalled();
});

it('не отправляет будущую минуту, затем сохраняет приём по Enter', async () => {
	const { update } = show();
	await openIntake();
	await userEvent.click(button('Сегодня'));
	hours().focus();
	await userEvent.keyboard('1216{Enter}');
	expect(save()).toBeDisabled();
	expect(update).not.toHaveBeenCalled();
	await userEvent.keyboard('{ArrowDown}{Enter}');
	await waitFor(() =>
		expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, { received_at: '2026-11-18T12:15:00' })
	);
});

it('после сохранения полей проверяет исходную версию и просит повторить выбор', async () => {
	const { editor, update } = show();
	await openIntake();
	await userEvent.keyboard('{ArrowUp}');
	const pending = Promise.withResolvers<boolean>();
	vi.spyOn(editor, 'flush').mockReturnValueOnce(pending.promise);
	await userEvent.click(save());
	expect(hours()).toBeDisabled();
	editor.receive(order(7, { version: 2 }));
	pending.resolve(true);
	expect(await screen.findByText(/Заказ изменился/)).toBeVisible();
	expect(update).not.toHaveBeenCalled();
	expect(screen.queryByRole('textbox')).toBeNull();
});

it('не повторяет запись после ответа 409 и загружает исправление коллеги', async () => {
	const fresh = order(7, { version: 2, received_at: '2026-11-14T20:12:00' });
	vi.spyOn(orders, 'getOrder').mockResolvedValue(fresh);
	const { editor, update } = show();
	update.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
	await openIntake();
	await userEvent.keyboard('{ArrowUp}{Enter}');
	expect(await screen.findByText(/Заказ изменился/)).toBeVisible();
	expect(editor.order.received_at).toBe(fresh.received_at);
	expect(update).toHaveBeenCalledTimes(1);
	expect(screen.queryByRole('textbox')).toBeNull();
});
