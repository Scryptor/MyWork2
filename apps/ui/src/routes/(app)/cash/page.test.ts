import { fireEvent, render, screen } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import type { CashBook } from '$api/CashBook';
import Page from './+page.svelte';

const cashBook = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/cash.js', () => ({ cashBook }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		me: { permissions: ['cash_view'] },
		cashSupported: true,
		settings: { timezone: 'Europe/Moscow' },
		points: [],
		activePoints: []
	}
}));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/cash') } }));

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
				refundable: 0
			}
		]
	};
}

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
