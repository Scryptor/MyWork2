import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { AuditEntry } from '$api/AuditEntry';
import { ApiError } from '#lib/api/client.js';
import * as orders from '#lib/api/orders.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { order, STATUSES } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from './editor.svelte.js';
import { createCardHistory } from './card-history.svelte.js';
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

function showChanges({ editable = true, supported = true, hidden = false } = {}) {
	const o = order(7, {
		status_id: 3,
		hidden_status_ids: hidden ? [5] : [],
		status_dates: [{ audit_id: 5, at: '2026-11-16T19:50:30' }]
	});
	const editor = createOrderEditor(o, { api: orders });
	const update = vi.spyOn(orders, 'updateOrder').mockResolvedValue({
		...o,
		version: 2,
		hidden_status_ids: hidden ? [] : [5]
	});
	const changes: AuditEntry[] = [
		{
			...entry(6, 'order.status_changed', 'Статус: «Диагностика» → «Готов»'),
			details: { from: 2, to: 3 }
		},
		{
			...entry(5, 'order.status_changed', 'Статус: «Принят» → «Диагностика»'),
			details: {
				from: 1,
				to: 2,
				from_kind: 'open',
				to_kind: 'diagnostics',
				from_issued: false,
				to_issued: false,
				intent: 'edit'
			}
		}
	];
	const timeline = render(
		OrderStatusTimeline,
		{
			editor,
			editable,
			visibilitySupported: supported,
			items: statusTimeline(changes, o, STATUSES),
			preview: 1
		},
		{ wrapper: Tooltip.Provider }
	);
	return {
		editor,
		update,
		reload: () => timeline.rerender({ items: statusTimeline(changes, editor.order, STATUSES) })
	};
}

const hide = /^Скрыть смену статуса/;
const restore = /^Восстановить смену статуса/;
async function askToHide() {
	await userEvent.click(button(/^Все статусы/));
	await userEvent.click(button(hide));
	return within(await screen.findByRole('alertdialog'));
}

it('после отмены ничего не пишет, после подтверждения скрывает только выбранную строку', async () => {
	const { update, reload } = showChanges();
	const dialog = await askToHide();
	expect(dialog.getByText(/на всех рабочих местах/)).toBeVisible();
	await userEvent.click(dialog.getByRole('button', { name: 'Отмена' }));
	expect(update).not.toHaveBeenCalled();
	expect(button(hide)).toHaveTextContent('Скрыть');
	await userEvent.click(button(hide));
	await userEvent.click(button('Скрыть из истории'));
	expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, {
		status_visibility: { audit_id: 5, hidden: true }
	});
	await reload();
	expect(screen.queryByText(/Диагностика/)).toBeNull();
	expect(screen.getByText(/Готов/)).toBeVisible();
	expect(button(/^Показать скрытые \(1\)/)).toBeVisible();
});

it('показывает скрытую строку за пределами свёрнутого списка и восстанавливает с её датой', async () => {
	const { update, reload } = showChanges({ hidden: true });
	expect(screen.queryByText(/Диагностика/)).toBeNull();
	await userEvent.click(button(/^Показать скрытые/));
	expect(screen.getByText('19:50')).toBeVisible();
	expect(button(restore)).toHaveTextContent('Восстановить');
	await userEvent.click(button(restore));
	expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, {
		status_visibility: { audit_id: 5, hidden: false }
	});
	await reload();
	expect(screen.getByText('19:50')).toBeVisible();
	expect(screen.queryByRole('button', { name: /скрытые/ })).toBeNull();
	expect(button(hide)).toBeVisible();
});

it('показывает счётчик за пределами ленты и даёт повторить чтение до восстановления строки', async () => {
	const old = order(7, {
		hidden_status_ids: [5],
		status_dates: [{ audit_id: 5, at: '2026-11-16T19:50:30' }]
	});
	const editor = createOrderEditor(old, { api: orders });
	const update = vi
		.spyOn(orders, 'updateOrder')
		.mockResolvedValue({ ...old, version: 2, hidden_status_ids: [] });
	const page = Array.from({ length: 500 }, (_, i) => entry(505 - i, 'order.updated', 'Правка'));
	page[0] = entry(505, 'order.status_changed', 'Готов');
	const hidden = {
		...entry(5, 'order.status_changed', 'Диагностика'),
		details: {
			from: 1,
			to: 2,
			intent: 'edit',
			from_kind: 'open',
			to_kind: 'diagnostics',
			from_issued: false,
			to_issued: false
		}
	};
	const orderHistory = vi
		.fn()
		.mockResolvedValueOnce({ items: page, total: 501 })
		.mockRejectedValueOnce(new Error('offline'))
		.mockResolvedValue({ items: [hidden], total: 501 });
	const journal = createCardHistory({ orderHistory }, { timelineMax: 500 });
	await journal.refresh(7);
	const items = () => statusTimeline(journal.timeline, editor.order, STATUSES);
	const timeline = render(
		OrderStatusTimeline,
		{
			journal,
			editor,
			editable: true,
			visibilitySupported: true,
			items: items()
		},
		{ wrapper: Tooltip.Provider }
	);
	expect(orderHistory).toHaveBeenCalledOnce();
	expect(screen.queryByText('19:50')).toBeNull();
	await userEvent.click(button('Показать скрытые (1)'));
	expect(await screen.findByRole('alert')).toHaveTextContent(/скрыт/);
	expect(update).not.toHaveBeenCalled();
	await userEvent.click(button(/Повторить/));
	await timeline.rerender({ items: items() });
	expect(orderHistory.mock.calls.map(([, q]) => q.before_id)).toEqual([undefined, 6, 6]);
	expect(screen.getByText('19:50')).toBeVisible();
	await userEvent.click(button(restore));
	expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, {
		status_visibility: { audit_id: 5, hidden: false }
	});
	editor.dispose();
});

it.each([{ editable: false }, { supported: false }])(
	'без прав или на старом сервере нет действий с видимостью %j',
	async (props) => {
		showChanges(props);
		await userEvent.click(button(/^Все статусы/));
		expect(screen.getByText('19:50')).toBeVisible();
		expect(screen.queryByRole('button', { name: hide })).toBeNull();
	}
);

it('при отказе сервера не скрывает строку', async () => {
	const { update } = showChanges();
	update.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права на изменение', null));
	const dialog = await askToHide();
	await userEvent.click(dialog.getByRole('button', { name: 'Скрыть из истории' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Нет права на изменение');
	expect(screen.getByText('19:50')).toBeVisible();
});

it('конфликт видимости обновляет заказ без повторной записи', async () => {
	const { editor, update } = showChanges();
	vi.spyOn(orders, 'getOrder').mockResolvedValue(order(7, { version: 2 }));
	update.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
	const dialog = await askToHide();
	await userEvent.click(dialog.getByRole('button', { name: 'Скрыть из истории' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Заказ изменился');
	expect(update).toHaveBeenCalledTimes(1);
	expect(editor.order.version).toBe(2);
});

it('после нового ответа от коллеги требует подтверждения заново', async () => {
	const { editor, update } = showChanges();
	const dialog = await askToHide();
	editor.receive({ ...editor.order, version: 2 });
	await userEvent.click(dialog.getByRole('button', { name: 'Скрыть из истории' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Заказ изменился');
	expect(update).not.toHaveBeenCalled();
});

it('правка заказа и скрытие уходят последовательно, каждая со своей версией', async () => {
	const { editor, update } = showChanges();
	const dialog = await askToHide();
	editor.autosave.edit('work_done', 'Ремонт');
	update
		.mockResolvedValueOnce({ ...editor.order, version: 2, work_done: 'Ремонт' })
		.mockResolvedValueOnce({
			...editor.order,
			version: 3,
			work_done: 'Ремонт',
			hidden_status_ids: [5]
		});
	await userEvent.click(dialog.getByRole('button', { name: 'Скрыть из истории' }));
	expect(update).toHaveBeenNthCalledWith(1, 7, 1, { work_done: 'Ремонт' });
	expect(update).toHaveBeenNthCalledWith(2, 7, 2, {
		status_visibility: { audit_id: 5, hidden: true }
	});
	expect(editor.order.version).toBe(3);
});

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
