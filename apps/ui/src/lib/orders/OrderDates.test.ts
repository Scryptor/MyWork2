import { fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import * as orders from '#lib/api/orders.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from './editor.svelte.js';
import OrderDates from './OrderDates.svelte';
import { settlement } from './payments.test-helper.js';

vi.mock('#lib/app/context.svelte.js', () => ({
	app: { settings: { timezone: 'Europe/Moscow' } }
}));

beforeEach(() => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date('2026-12-12T20:59:59Z'));
	serverClock.sync('2026-12-12T23:59:59', 'Europe/Moscow');
});

afterEach(() => {
	vi.restoreAllMocks();
	vi.useRealTimers();
});

it.each([true, false])(
	'своё автосохранение не мешает исправить дату, ввод до открытия — %s',
	async (before) => {
		const old = order(7);
		const update = vi
			.spyOn(orders, 'updateOrder')
			.mockResolvedValueOnce({ ...old, version: 2, work_done: 'Ремонт' })
			.mockResolvedValueOnce({ ...old, version: 3 });
		const editor = createOrderEditor(old, { api: orders });
		render(OrderDates, { editor, issued: false, editable: true });
		if (before) editor.autosave.edit('work_done', 'Ремонт');
		await fireEvent.click(screen.getByRole('button', { name: 'Изменить даты' }));
		if (!before) editor.autosave.edit('work_done', 'Ремонт');
		await fireEvent.input(screen.getByRole('textbox', { name: /Дата приёма/ }), {
			target: { value: '01.11.2026' }
		});
		await fireEvent.click(screen.getByRole('button', { name: /Сохранить/ }));
		await vi.advanceTimersByTimeAsync(1);
		expect(update).toHaveBeenNthCalledWith(1, 7, 1, { work_done: 'Ремонт' });
		expect(update).toHaveBeenNthCalledWith(2, 7, 2, { received_at: '2026-11-01T10:24:00' });
		expect(screen.queryByText(/Заказ изменился/)).toBeNull();
		expect(screen.getByRole('dialog')).toHaveAttribute('data-state', 'closed');
	}
);

it.each([
	{ received_at: '2026-11-12T10:24:00' },
	{ issued_at: '2026-11-15T21:24:00' },
	{ status_dates: [{ audit_id: 2, at: '2026-11-16T10:24:00' }] }
])('своё сохранение с изменившимися датами не разрешает затереть их — %j', async (change) => {
	const old = order(7);
	const update = vi
		.spyOn(orders, 'updateOrder')
		.mockResolvedValue({ ...old, version: 2, work_done: 'Ремонт', ...change });
	const editor = createOrderEditor(old, { api: orders });
	render(OrderDates, { editor, issued: false, editable: true });
	editor.autosave.edit('work_done', 'Ремонт');
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить даты' }));
	await fireEvent.input(screen.getByRole('textbox', { name: /Дата приёма/ }), {
		target: { value: '01.11.2026' }
	});
	await fireEvent.click(screen.getByRole('button', { name: /Сохранить/ }));
	await vi.advanceTimersByTimeAsync(1);
	expect(update).toHaveBeenCalledExactlyOnceWith(7, 1, { work_done: 'Ремонт' });
	expect(screen.getByText(/Заказ изменился/)).toBeVisible();
});

it('после обновления версии в открытом диалоге просит повторить выбор даты', async () => {
	const old = order(7);
	const editor = createOrderEditor(old);
	const save = vi.spyOn(orders, 'updateOrder').mockResolvedValue(order(7, { version: 3 }));
	render(OrderDates, { editor, issued: false, editable: true });
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить даты' }));
	const field = screen.getByRole('textbox', { name: /Дата приёма/ });
	await fireEvent.input(field, { target: { value: '01.11.2026' } });
	editor.receive(order(7, { version: 2, internal_comment: 'Уточнение' }));
	await fireEvent.click(screen.getByRole('button', { name: /Сохранить/ }));
	await vi.advanceTimersByTimeAsync(1);
	expect(save).not.toHaveBeenCalled();
	expect(screen.getByText(/Заказ изменился/)).toBeVisible();
	expect(field).toHaveValue('15.11.2026');
});

it('позволяет поставить время выдачи в день приёма даже при пустой дате', async () => {
	const current = order(7, { received_at: '2026-12-12T10:15:36', issued_at: null });
	const editor = createOrderEditor(current);
	const save = vi.spyOn(orders, 'updateOrder').mockResolvedValue({
		...current,
		version: 2,
		issued_at: '2026-12-12T19:50:00'
	});
	render(OrderDates, { editor, issued: true, editable: true });
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить даты' }));
	const field = screen.getByRole('textbox', { name: /Дата выдачи/ });
	await fireEvent.input(field, { target: { value: '12.12.2026' } });
	const hours = screen.getByRole('textbox', { name: 'Часы' });
	expect(hours).toHaveValue('23');
	await fireEvent.click(hours);
	await fireEvent.click(screen.getByRole('button', { name: 'Часы 19' }));
	await fireEvent.click(screen.getByRole('button', { name: 'Минуты 50' }));
	await fireEvent.click(screen.getByRole('button', { name: /Сохранить/ }));
	await vi.advanceTimersByTimeAsync(1);
	expect(save).toHaveBeenCalledExactlyOnceWith(7, 1, { issued_at: '2026-12-12T19:50:00' });
});

it('очистка даты выдачи отправляет только issued_at и сохраняет время перехода', async () => {
	const at = '2026-12-10T12:15:36';
	const current = order(7, { issued_at: at, status_dates: [{ audit_id: 19, at }] });
	const editor = createOrderEditor(current);
	const save = vi.spyOn(orders, 'updateOrder').mockResolvedValue({
		...current,
		version: 2,
		issued_at: null
	});
	render(OrderDates, { editor, issued: true, editable: true });
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить даты' }));
	const field = screen.getByRole('textbox', { name: /Дата выдачи/ });
	await fireEvent.input(field, { target: { value: '' } });
	await fireEvent.click(screen.getByRole('button', { name: /Сохранить/ }));
	await vi.advanceTimersByTimeAsync(1);
	expect(save).toHaveBeenCalledExactlyOnceWith(7, 1, { issued_at: null });
	expect(screen.queryByText(/выдан 10\.12\.2026/)).toBeNull();
	expect(editor.order.status_dates).toEqual([{ audit_id: 19, at }]);
});

it('показывает сохранённую дату выдачи, если статус изменён', async () => {
	const editor = createOrderEditor(order(7, { issued_at: '2026-12-10T12:15:36' }));
	render(OrderDates, { editor, issued: false, editable: true });
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить даты' }));
	expect(screen.getByRole('textbox', { name: /Дата выдачи/ })).toHaveValue('10.12.2026');
});

it('выкуп не показывается как передача клиенту', () => {
	const editor = createOrderEditor(
		order(7, {
			issued_at: '2026-12-11T13:14:15',
			settlement: settlement('buyout', { buyout: 400_000 })
		})
	);
	render(OrderDates, { editor, issued: true });
	expect(screen.getByText('Выкуп сервисом')).toBeVisible();
	expect(screen.queryByText(/Выдал|выдан /)).toBeNull();
});

function show(issued_at: string | null, issued = true) {
	const editor = createOrderEditor(order(7, { issued_at }));
	render(OrderDates, { editor, issued });
	return editor;
}

it('сохраняет даты заказа и показывает другой день операции, даже при выдаче без даты', () => {
	const editor = createOrderEditor(
		order(7, {
			received_at: '2026-11-15T10:24:00',
			issued_at: null,
			received_by: { user_id: 2, name: 'Тестова Анна Александровна', at: '2026-12-01T10:11:12' },
			issued_by: { user_id: 3, name: 'Игорь', at: '2026-12-11T13:14:15' }
		})
	);
	render(OrderDates, { editor, issued: true });
	expect(screen.getByText('Приёмщик: Тестова Анна Александровна · 01.12.2026')).toBeVisible();
	expect(screen.getByText('Выдал: Игорь · 11.12.2026')).toBeVisible();
	expect(screen.queryByText(/выдан |назад/)).toBeNull();
});

it('различает открытый режим и отсутствие исполнителя, не повторяет дату совпавшего дня', () => {
	const editor = createOrderEditor(
		order(7, {
			received_by: { user_id: null, name: '', at: '2026-11-15T10:24:00' }
		})
	);
	render(OrderDates, { editor, issued: false });
	expect(screen.getByText('Приёмщик: Без входа')).toBeVisible();
	expect(screen.getByText('Выдал: —')).toBeVisible();
});

it.each([
	['2026-12-11T23:59:59', '1 день назад'],
	['2026-12-10T00:01:00', '2 дня назад'],
	['2026-12-06T09:05:00', '6 дней назад'],
	['2026-12-01T10:00:00', '11 дней назад'],
	['2026-11-21T11:00:00', '21 день назад']
])('для даты %s показывает календарный срок «%s» без права правки', (date, label) => {
	show(date);
	expect(screen.getByText(label)).toBeInTheDocument();
	expect(screen.queryByRole('button', { name: 'Изменить даты' })).toBeNull();
});

it('обновляется в полночь мастерской, даже если с выдачи прошла секунда', async () => {
	show('2026-12-12T23:59:59');
	expect(screen.getByText('выдан 12.12.2026')).toBeInTheDocument();
	expect(screen.getByText('Сегодня')).toBeInTheDocument();
	vi.advanceTimersByTime(1000);
	await tick();
	expect(screen.getByText('1 день назад')).toBeInTheDocument();
});

it('сохраняет смысл предыдущей выдачи после возврата и реагирует на правку дат', async () => {
	const editor = show('2026-12-06T09:05:00', false);
	expect(screen.getByText('выдавался 06.12.2026')).toBeInTheDocument();
	expect(screen.getByText('6 дней назад')).toBeInTheDocument();
	editor.receive(order(7, { version: 2, issued_at: '2026-12-08T09:05:00' }));
	await tick();
	expect(screen.getByText('4 дня назад')).toBeInTheDocument();
	editor.receive(order(7, { version: 3, issued_at: null }));
	await tick();
	expect(screen.queryByText(/выдавался|назад/)).toBeNull();
});

it.each([null, '2026-02-30T12:00:00', '2026-12-13T00:00:00'])(
	'не подставляет срок при отсутствующей, ошибочной или будущей дате %s',
	(date) => {
		show(date);
		expect(screen.queryByText(/назад|Сегодня/)).toBeNull();
	}
);

it('в компактной шапке без права правки открывает сведения, но не изменение дат', async () => {
	const editor = createOrderEditor(order(7, { issued_at: '2026-12-06T09:05:00' }));
	render(OrderDates, { editor, issued: true, compact: true, pointName: 'Центр' });
	expect(screen.queryByText('6 дней назад')).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: /Даты и сотрудники/ }));
	await tick();
	expect(screen.getByText('6 дней назад')).toBeVisible();
	expect(screen.getByText('Центр')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Изменить даты' })).toBeNull();
});
