import { render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { serverClock } from '#lib/api/server-clock.svelte.js';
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

afterEach(() => vi.useRealTimers());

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
