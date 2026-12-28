import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import type { CashBook } from '$api/CashBook';
import type { CashOpening } from '$api/CashOpening';
import Page from './+page.svelte';

const cashBook = vi.hoisted(() => vi.fn());
const cashOpening = vi.hoisted(() => vi.fn());
const support = vi.hoisted(() => ({ opening: true, permissions: ['cash_view'] }));
vi.mock('#lib/api/cash.js', () => ({ cashBook, cashOpening }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		me: {
			get permissions() {
				return support.permissions;
			}
		},
		cashSupported: true,
		get cashOpeningSupported() {
			return support.opening;
		},
		settings: { timezone: 'Europe/Moscow' },
		points: [],
		activePoints: []
	}
}));
const goto = vi.hoisted(() => vi.fn());
vi.mock('$app/navigation', () => ({ goto }));
vi.mock('$app/state', async () => {
	const { SvelteURL } = await import('svelte/reactivity');
	const url = new SvelteURL('http://localhost/cash');
	goto.mockImplementation(async (target: string) => {
		url.href = new URL(target, url).href;
	});
	return { page: { url } };
});
beforeEach(async () => {
	support.opening = true;
	support.permissions = ['cash_view'];
	await goto('/cash');
	cashOpening.mockReset();
});

function book(id: number): CashBook {
	const totals = { opening: 0, income: 200, expense: 0, transfer: 0, adjustment: 0, closing: 200 };
	return {
		shift: null,
		totals,
		selected: totals,
		total: 2,
		estimated: false,
		by_point: [],
		by_method: [],
		by_category: [],
		by_employee: [],
		items: [
			{
				id,
				kind: 'income',
				day: '2026-12-10',
				payment_time: null,
				created_at: '2026-12-10T12:15:00',
				point_id: 0,
				point: 'Без точки',
				target_point_id: null,
				target_point: null,
				method: 'cash',
				amount: 100,
				category: 'Продажа',
				contact: '',
				note: `Операция ${id}`,
				employee: '',
				received_by: '',
				order_id: null,
				related_id: null,
				estimated: false,
				expected: null,
				counted: null,
				can_reverse: false,
				warranty_order_id: null,
				refundable: 0
			}
		]
	};
}

function emptyBook(amount: number) {
	const b = book(1);
	b.total = 0;
	b.items = [];
	b.totals = { ...b.totals, opening: amount, closing: amount, income: 0 };
	return b;
}

const opening = { name: /^На начало/ };
const details = { name: /^Из чего сложился остаток/ };
const previous = {
	...book(1).items[0]!,
	day: '2026-11-30',
	kind: 'payment' as const,
	order_id: 17,
	method: null,
	amount: 12345
};

it('на старом сервере виден остаток без кнопки и запросов расшифровки', async () => {
	support.opening = false;
	support.permissions.push('cash_manage');
	await goto('/cash?p=all&period=custom&from=2026-12-01');
	cashBook.mockReset().mockResolvedValue(emptyBook(10345));
	render(Page, {}, { wrapper: Tooltip.Provider });
	expect(await screen.findByText('На начало')).toBeVisible();
	expect(screen.queryByRole('button', opening)).toBeNull();
	expect(screen.getByRole('button', { name: 'Начальный остаток' })).toBeVisible();
	expect(cashOpening).not.toHaveBeenCalled();
});

it('показывает остаток по всем способам при пустой выборке и подгружает операции по страницам', async () => {
	await goto('/cash?p=0&period=custom&from=2026-12-01&to=2026-12-15&method=card&q=поиск');
	cashBook.mockReset().mockResolvedValue(emptyBook(10345));
	cashOpening
		.mockResolvedValueOnce({ amount: 10345, total: 2, items: [previous] })
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Ошибка кассы', null))
		.mockResolvedValueOnce({
			amount: 10345,
			total: 2,
			items: [{ ...previous, id: 2, kind: 'expense', order_id: null, amount: -2000 }]
		});
	render(Page, {}, { wrapper: Tooltip.Provider });
	const toggle = await screen.findByRole('button', opening);
	expect(toggle).toHaveAttribute('aria-expanded', 'false');
	expect(toggle).toHaveAccessibleName(/103,45/);
	expect(cashOpening).not.toHaveBeenCalled();
	toggle.focus();
	await userEvent.keyboard('{Enter}');
	const region = within(await screen.findByRole('region', details));
	expect(await region.findByRole('button', { name: 'Заказ № 17' })).toBeVisible();
	expect(region.getByText(/\+123,45/)).toBeVisible();
	expect(region.getByText('30.11.2026')).toBeVisible();
	expect(region.getByText('Без точки')).toBeVisible();
	expect(region.getByText(/«Не указан».*способ оплаты/)).toBeVisible();
	expect(screen.queryByText(/Нет операций за выбранный период/)).toBeNull();
	expect(screen.queryByRole('button', { name: 'Начальный остаток' })).toBeNull();
	await userEvent.click(region.getByRole('button', { name: /^Показать ещё/ }));
	expect(await region.findByRole('alert')).toBeVisible();
	expect(region.getByText(/\+123,45/)).toBeVisible();
	await userEvent.click(region.getByRole('button', { name: 'Повторить' }));
	expect(await region.findByText(/−20/)).toBeVisible();
	expect(cashOpening.mock.calls.map(([q]) => q)).toEqual(
		[0, 1, 1].map((offset) => ({ day: '2026-12-01', point_id: 0, offset, limit: 100 }))
	);
	await userEvent.click(region.getByRole('button', { name: 'Свернуть расшифровку' }));
	expect(screen.queryByRole('region', details)).toBeNull();
	expect(toggle).toHaveFocus();
});

it('при смене точки и периода закрывает расшифровку и не показывает запоздалый ответ', async () => {
	const pending = Promise.withResolvers<CashOpening>();
	await goto('/cash?p=0&period=custom&from=2026-12-01');
	cashBook.mockReset().mockResolvedValueOnce(emptyBook(12345)).mockResolvedValue(emptyBook(0));
	cashOpening
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValue({ amount: 0, total: 0, items: [] });
	render(Page, {}, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', opening));
	expect(screen.getByText(/Загружаем расшифровку/)).toBeVisible();
	await goto('/cash?p=all&period=custom&from=2026-12-01');
	const toggle = await screen.findByRole('button', opening);
	expect(toggle).toHaveAttribute('aria-expanded', 'false');
	await userEvent.click(toggle);
	pending.resolve({ amount: 12345, total: 1, items: [previous] });
	expect(await screen.findByText(/Нет операций, повлиявших на остаток/)).toBeVisible();
	expect(screen.queryByText(/\+123,45/)).toBeNull();
	expect(cashOpening.mock.calls[1]![0]).toEqual({ day: '2026-12-01', offset: 0, limit: 100 });
	await goto('/cash?p=all&period=custom&from=2026-11-01');
	expect(await screen.findByRole('button', opening)).toHaveAttribute('aria-expanded', 'false');
});

it('фоновое обновление сохраняет вторую страницу и прокрутку до изменения суммы', async () => {
	const items = Array.from({ length: 101 }, (_, index) => ({
		...previous,
		id: index + 1,
		order_id: index + 1,
		amount: 100,
		method: 'cash'
	}));
	let point = 'Центр';
	cashBook.mockReset().mockImplementation(async () => emptyBook(10100));
	cashOpening.mockImplementation(async ({ limit, offset }) => ({
		amount: 10100,
		total: items.length,
		items: items.slice(offset, offset + limit).map((row) => ({ ...row, point }))
	}));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', opening));
	await userEvent.click(await screen.findByRole('button', { name: /^Показать ещё/ }));
	const last = screen.getByRole('button', { name: 'Заказ № 101' });
	const scroll = screen.getByRole('table', { name: 'Операции в остатке' }).parentElement!;
	scroll.scrollTop = 350;
	point = 'Север';
	window.dispatchEvent(new Event('focus'));
	await screen.findAllByText('Север');
	expect(last).toBeVisible();
	expect(scroll.scrollTop).toBe(350);
	expect(screen.queryByRole('button', { name: /^Показать ещё/ })).toBeNull();
	point = 'Запад';
	await goto('/cash?p=0&method=card');
	await screen.findAllByText('Запад');
	expect(last).toBeVisible();
	expect(scroll.scrollTop).toBe(350);
	expect(screen.getByText('Нет операций по выбранным фильтрам')).toBeVisible();
	expect(screen.queryByText(/За выбранный период операций нет/)).toBeNull();
	cashBook.mockResolvedValue(emptyBook(0));
	cashOpening.mockResolvedValue({ amount: 0, total: 0, items: [] });
	window.dispatchEvent(new Event('focus'));
	expect(await screen.findByText(/Нет операций, повлиявших на остаток/)).toBeVisible();
	expect(screen.queryByText('Заказ № 101')).toBeNull();
});

it('отказ в доступе при дозагрузке скрывает полученные строки до повторной сверки', async () => {
	cashBook.mockReset().mockImplementation(async () => emptyBook(12345));
	cashOpening
		.mockResolvedValueOnce({ amount: 12345, total: 2, items: [previous] })
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет доступа', null))
		.mockResolvedValueOnce({ amount: 12345, total: 1, items: [previous] });
	render(Page, {}, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', opening));
	await userEvent.click(await screen.findByRole('button', { name: /^Показать ещё/ }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Нет доступа');
	expect(screen.queryByText(/\+123,45/)).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(await screen.findByText(/\+123,45/)).toBeVisible();
	expect(cashOpening.mock.calls.map(([q]) => q.offset)).toEqual([0, 1, 0]);
});

it('не смешивает страницы, если между запросами добавили оплату и её отмену', async () => {
	cashBook.mockReset().mockImplementation(async () => emptyBook(24690));
	const older = { ...previous, id: 2, order_id: 18 };
	const added = { ...previous, id: 3, order_id: 19 };
	const cancelled = { ...added, id: 4, amount: -12345, kind: 'payment_cancel' };
	cashOpening
		.mockResolvedValueOnce({ amount: 24690, total: 2, items: [previous] })
		.mockResolvedValueOnce({ amount: 24690, total: 4, items: [added, previous, older] })
		.mockResolvedValueOnce({ amount: 24690, total: 4, items: [cancelled, added, previous, older] });
	render(Page, {}, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', opening));
	await userEvent.click(await screen.findByRole('button', { name: /^Показать ещё/ }));
	expect(await screen.findByText(/Состав операций изменился/)).toBeVisible();
	expect(screen.queryByText('Заказ № 17')).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Обновить' }));
	expect(await screen.findByText('Отмена платежа')).toBeVisible();
	expect(screen.getAllByText('Заказ № 19')).toHaveLength(2);
	expect(screen.queryByRole('button', { name: /^Показать ещё/ })).toBeNull();
});

it.each([true, false])(
	'дозагрузка при сдвиге страниц опирается на принятые строки, фоновое чтение прервано — %s',
	async (interrupt) => {
		const rows = Array.from({ length: 200 }, (_, index) => ({
			...previous,
			id: 200 - index,
			order_id: 200 - index,
			amount: 100
		}));
		const added = { ...previous, id: 201, order_id: 201 };
		const cancelled = { ...added, id: 202, amount: -12345, kind: 'payment_cancel' as const };
		const fresh = [cancelled, added, ...rows];
		const pending = Promise.withResolvers<CashOpening>();
		const started = Promise.withResolvers<AbortSignal>();
		cashBook.mockReset().mockImplementation(async () => emptyBook(20000));
		cashOpening
			.mockResolvedValueOnce({ amount: 20000, total: 200, items: rows.slice(0, 100) })
			.mockResolvedValueOnce({ amount: 20000, total: 202, items: fresh.slice(0, 100) })
			.mockImplementationOnce((_, signal) => {
				started.resolve(signal);
				return pending.promise;
			})
			.mockImplementationOnce(async ({ offset, limit }) => ({
				amount: 20000,
				total: 202,
				items: fresh.slice(offset, offset + limit)
			}))
			.mockRejectedValue(new ApiError(0, 'network', 'Сеть недоступна', null));
		render(Page, {}, { wrapper: Tooltip.Provider });
		await userEvent.click(await screen.findByRole('button', opening));
		const more = await screen.findByRole('button', { name: /^Показать ещё · 100 из 200/ });
		window.dispatchEvent(new Event('focus'));
		const signal = await started.promise;
		expect(cashOpening.mock.calls[2]![0]).toMatchObject({ offset: 100, limit: 2 });
		expect(screen.queryByText('Отмена платежа')).toBeNull();
		if (interrupt) await userEvent.click(more);
		pending.resolve({ amount: 20000, total: 202, items: fresh.slice(100, 102) });
		if (interrupt) {
			expect(signal.aborted).toBe(true);
			expect(screen.getByText('Состав операций изменился')).toBeVisible();
			expect(screen.queryByRole('table', { name: 'Операции в остатке' })).toBeNull();
		} else {
			expect(await screen.findByText('Отмена платежа')).toBeVisible();
			await userEvent.click(screen.getByRole('button', { name: /^Показать ещё · 102 из 202/ }));
			expect(await screen.findByText('Заказ № 1')).toBeVisible();
			expect(screen.queryByRole('button', { name: /^Показать ещё/ })).toBeNull();
		}
	}
);

it('после расхождения перечитывает сводку и расшифровку вместе', async () => {
	cashBook.mockReset().mockResolvedValueOnce(emptyBook(500)).mockResolvedValue(emptyBook(12345));
	cashOpening.mockResolvedValue({ amount: 12345, total: 1, items: [previous] });
	render(Page, {}, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', opening));
	const region = within(await screen.findByRole('region', details));
	expect(await region.findByText(/Остаток изменился/)).toBeVisible();
	expect(region.queryByText(/\+123,45/)).toBeNull();
	await userEvent.click(region.getByRole('button', { name: 'Обновить' }));
	expect(await screen.findByText(/\+123,45/)).toBeVisible();
	expect(screen.getByRole('button', opening)).toHaveAccessibleName(/123,45/);
});

it('за всё время нет даты начала для расшифровки', async () => {
	await goto('/cash?period=all');
	cashBook.mockReset().mockResolvedValue(emptyBook(0));
	render(Page, {}, { wrapper: Tooltip.Provider });
	expect(await screen.findByText('На начало')).toBeVisible();
	expect(screen.queryByRole('button', opening)).toBeNull();
});

it('смена вкладок сохраняет загруженные страницы, фильтр журнала меняет запрос', async () => {
	cashBook
		.mockReset()
		.mockResolvedValueOnce(book(1))
		.mockResolvedValueOnce(book(2))
		.mockResolvedValue(book(3));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await fireEvent.click(await screen.findByRole('button', { name: /^Показать ещё/ }));
	await screen.findByText('Операция 2');
	for (const name of ['По способам', 'По точкам', 'Журнал'])
		await fireEvent.click(screen.getByRole('tab', { name }));
	expect(cashBook).toHaveBeenCalledTimes(2);
	expect(screen.getByText('Операция 2')).toBeVisible();
	const field = screen.getByRole('searchbox', { name: 'Поиск по кассе' });
	await fireEvent.input(field, { target: { value: 'иванов ' } });
	await fireEvent.click(screen.getByRole('tab', { name: 'По способам' }));
	expect(cashBook).toHaveBeenCalledTimes(2);
	await fireEvent.click(screen.getByRole('tab', { name: 'Журнал' }));
	expect(cashBook.mock.calls[2]![0]).toMatchObject({ offset: 0, search: 'иванов' });
	expect(screen.getByRole('searchbox', { name: 'Поиск по кассе' })).toHaveValue('иванов ');
});

it.each([0, 403])(
	'ошибка %i при подгрузке журнала определяет, что показать и какую страницу повторить',
	async (status) => {
		cashBook
			.mockReset()
			.mockResolvedValueOnce(book(1))
			.mockRejectedValueOnce(
				new ApiError(status, status ? 'forbidden' : 'network', 'Ошибка кассы', null)
			)
			.mockResolvedValueOnce(book(status ? 1 : 2));
		render(Page, {}, { wrapper: Tooltip.Provider });
		await fireEvent.click(await screen.findByRole('button', { name: /^Показать ещё/ }));
		const retry = await screen.findByRole('button', { name: 'Повторить' });
		expect(screen.queryByText('Операция 1') !== null).toBe(status === 0);
		expect(screen.queryByRole('region', { name: 'Остатки за период' }) !== null).toBe(status === 0);
		expect(screen.queryByRole('button', { name: /^Показать ещё/ })).toBeNull();
		await fireEvent.click(retry);
		expect(await screen.findByText(status ? 'Операция 1' : 'Операция 2')).toBeVisible();
		expect(cashBook.mock.calls.map(([q]) => q.offset)).toEqual([0, 1, status ? 0 : 1]);
	}
);
