import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ReportView } from './view.js';

// Report controls read their values from the current URL view.
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/masters.js', () => ({ listMasters: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { points: [], can: () => true }
}));

import { listMasters } from '#lib/api/masters.js';
import { orderValues } from '#lib/api/orders.js';
import ReportFilters from './ReportFilters.svelte';

const view: ReportView = {
	tab: 'orders',
	period: 'month',
	from: null,
	to: null,
	groupBy: 'master'
};

const today = '2026-11-25';

function periodTrigger() {
	const trigger = screen.getByRole('button', { name: /^Период/ });
	// У JSDOM нет раскладки: задаём якорь для позиционирования всплывающего элемента.
	vi.spyOn(trigger, 'getClientRects').mockReturnValue([
		trigger.getBoundingClientRect()
	] as unknown as DOMRectList);
	return trigger;
}

describe('ReportFilters', () => {
	it.each(['orders', 'moves'] as const)(
		'changes the %s report only when the period is applied',
		async (tab) => {
			const onchange = vi.fn();
			const existing = { ...view, tab, brand: 'Acme', servicePointId: 8 };
			render(ReportFilters, { view: existing, today, onchange });
			const trigger = periodTrigger();
			trigger.focus();
			await userEvent.keyboard('{Enter}');
			await userEvent.click(screen.getByRole('button', { name: 'Вчера' }));
			expect(onchange).not.toHaveBeenCalled();
			await userEvent.click(screen.getByRole('button', { name: 'Применить' }));
			expect(onchange.mock.calls[0]?.[0](existing)).toEqual({
				...existing,
				period: 'yesterday',
				from: null,
				to: null
			});
		}
	);

	it.each([
		[{ deviceType: 'Телефон', brand: 'Acme' }, 'Тип устройства', 'Снять фильтр «Бренд»: Acme'],
		[{ deviceType: 'Телефон', brand: 'Acme' }, 'Бренд', 'Снять фильтр «Тип устройства»: Телефон'],
		[{ brand: 'Acme' }, 'Бренд', 'Ещё фильтры']
	] as const)('keeps keyboard focus after removing a chip from %j', async (extra, remove, next) => {
		const filtered = { ...view, ...extra };
		const onchange = vi.fn();
		const { rerender } = render(ReportFilters, { view: filtered, today, onchange });
		screen.getByRole('button', { name: new RegExp(`Снять фильтр «${remove}»`) }).focus();
		await userEvent.keyboard('{Enter}');
		await rerender({ view: onchange.mock.calls[0]?.[0](filtered), today, onchange });
		expect(screen.getByRole('button', { name: next })).toHaveFocus();
	});

	it('keeps filters from a saved address visible and removable if a catalog entry is gone', () => {
		render(ReportFilters, {
			view: { ...view, masterUserId: 7, servicePointId: 8 },
			today,
			onchange: vi.fn()
		});
		expect(screen.getByRole('combobox', { name: 'Мастер' })).toHaveTextContent('Мастер № 7');
		const point = screen.getByRole('combobox', { name: 'Точка' });
		expect(point).toHaveTextContent('Точка № 8');
		expect(point).toBeEnabled();
	});

	it('explains a saved reversed custom range before the picker is opened', () => {
		render(ReportFilters, {
			view: { ...view, period: 'custom', from: '2026-11-25', to: '2026-11-01' },
			today,
			onchange: vi.fn()
		});
		expect(screen.getByText('Начало периода позже конца')).toBeVisible();
	});

	it('keeps a saved open-ended period when reopening the report filters', async () => {
		const onchange = vi.fn();
		render(ReportFilters, {
			view: { ...view, period: 'custom', from: '2026-11-11', to: null },
			today,
			onchange
		});
		await userEvent.click(periodTrigger());
		expect(screen.getByRole('textbox', { name: 'С' })).toHaveValue('11.11.2026');
		expect(screen.getByRole('textbox', { name: 'По' })).toHaveValue('');
	});

	it('can reveal extra filters and remove one from the address while collapsed', async () => {
		const onchange = vi.fn();
		const filtered = { ...view, brand: 'Acme', deviceType: 'Телефон' };
		render(ReportFilters, { view: filtered, today, onchange });
		const toggle = screen.getByRole('button', { name: /Ещё фильтры/ });
		expect(toggle).toHaveAttribute('aria-expanded', 'false');
		expect(screen.queryByRole('combobox', { name: 'Бренд' })).toBeNull();
		await userEvent.click(screen.getByRole('button', { name: 'Снять фильтр «Бренд»: Acme' }));
		expect(onchange.mock.calls[0]?.[0](filtered)).toEqual({ ...filtered, brand: undefined });
		toggle.focus();
		await userEvent.keyboard('{Enter}');
		expect(toggle).toHaveAttribute('aria-expanded', 'true');
		expect(screen.getByRole('combobox', { name: 'Бренд' })).toHaveValue('Acme');
	});

	it('пробел между словами бренда не пропадает после паузы', async () => {
		const onchange = vi.fn();
		const { rerender } = render(ReportFilters, { view, today, onchange });
		const ui = userEvent.setup();
		await ui.click(screen.getByRole('button', { name: /Ещё фильтры/ }));
		const field = screen.getByRole('combobox', { name: 'Бренд' });
		await ui.type(field, 'Western ');
		await waitFor(() => expect(onchange).toHaveBeenCalledOnce());
		const first = onchange.mock.calls[0]![0](view);
		expect(first.brand).toBe('Western');
		await rerender({ view: first, today, onchange });
		expect(field).toHaveValue('Western ');
		await ui.type(field, 'Digital');
		await ui.tab();
		const next = onchange.mock.lastCall![0](first);
		expect(next.brand).toBe('Western Digital');
		await rerender({ view: next, today, onchange });
		await ui.click(screen.getByRole('button', { name: 'Снять фильтр «Бренд»: Western Digital' }));
		await rerender({ view: onchange.mock.lastCall![0](next), today, onchange });
		expect(field).toHaveValue('');
	});

	it('applies a typed brand as a replacement of the history entry', async () => {
		const onchange = vi.fn();
		render(ReportFilters, { view, today, onchange });
		await userEvent.click(screen.getByRole('button', { name: /Ещё фильтры/ }));
		await userEvent.type(screen.getByRole('combobox', { name: 'Бренд' }), 'Acme');
		await userEvent.tab();
		expect(onchange).toHaveBeenCalled();
		for (const call of onchange.mock.calls) expect(call[1]).toBe(true);
	});
});

it('приём и выдача сразу показывает период, точку и тип устройства и не запрашивает мастеров', async () => {
	vi.mocked(listMasters).mockClear();
	vi.mocked(orderValues).mockClear();
	const current: ReportView = { ...view, tab: 'handoffs', handoffPage: 2 };
	const onchange = vi.fn();
	render(ReportFilters, { view: current, today, onchange });
	expect(periodTrigger()).toBeVisible();
	expect(screen.getByRole('combobox', { name: 'Точка' })).toHaveTextContent('Все точки');
	expect(screen.queryByRole('button', { name: /Ещё фильтры/ })).toBeNull();
	const device = screen.getByRole('combobox', { name: 'Тип устройства' });
	await userEvent.type(device, 'Часы');
	await userEvent.tab();
	expect(onchange.mock.calls.at(-1)?.[0](current)).toMatchObject({ deviceType: 'Часы' });
	await waitFor(() =>
		expect(orderValues).toHaveBeenCalledWith(
			'device_type',
			'Часы',
			undefined,
			expect.any(AbortSignal)
		)
	);
	expect(listMasters).not.toHaveBeenCalled();
});

it('на складе можно выбрать «Без точки» и вернуться ко всем точкам', async () => {
	const ui = userEvent.setup();
	const onchange = vi.fn();
	const current: ReportView = { ...view, tab: 'stock' };
	const { rerender } = render(ReportFilters, { view: current, today, onchange });
	const combo = screen.getByRole('combobox', { name: 'Точка' });
	expect(combo).toHaveTextContent('Все точки');
	combo.focus();
	await ui.keyboard('{Enter}');
	await ui.click(await screen.findByText('Без точки', { selector: '[role="option"]' }));
	expect(onchange).toHaveBeenCalledOnce();
	const unassigned = onchange.mock.calls[0]![0](current);
	expect(unassigned.servicePointId).toBe(0);
	await rerender({ view: unassigned, today, onchange });
	expect(combo).toHaveTextContent('Без точки');
	combo.focus();
	await ui.keyboard('{Enter}');
	await ui.click(await screen.findByText('Все точки', { selector: '[role="option"]' }));
	expect(onchange).toHaveBeenCalledTimes(2);
	const all = onchange.mock.calls[1]![0](unassigned);
	expect(all.servicePointId).toBeUndefined();
	await rerender({ view: all, today, onchange });
	expect(combo).toHaveTextContent('Все точки');
	expect(screen.queryByRole('combobox', { name: 'Мастер' })).toBeNull();
});
