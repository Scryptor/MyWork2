import { render, screen } from '@testing-library/svelte';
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

import ReportFilters from './ReportFilters.svelte';

const view: ReportView = {
	tab: 'orders',
	period: 'month',
	from: null,
	to: null,
	groupBy: 'master'
};

const today = '2026-11-25';

describe('ReportFilters', () => {
	it('shows the preset and the actual dates through the enterprise day', async () => {
		const onchange = vi.fn();
		render(ReportFilters, { view, today, onchange });
		expect(screen.getByRole('combobox', { name: 'Период' })).toHaveTextContent('Месяц');
		const range = screen.getByRole('button', { name: /1–25 ноября 2026/ });
		range.focus();
		await userEvent.keyboard('{Enter}');
		expect(onchange.mock.calls[0]?.[0](view)).toMatchObject({
			period: 'custom',
			from: '2026-11-01',
			to: today
		});
	});

	it('focuses the start date after the keyboard opens the custom dates', async () => {
		const onchange = vi.fn();
		const { rerender } = render(ReportFilters, { view, today, onchange });
		screen.getByRole('button', { name: /1–25 ноября 2026/ }).focus();
		await userEvent.keyboard('{Enter}');
		await rerender({ view: onchange.mock.calls[0]?.[0](view), today, onchange });
		expect(screen.getByRole('textbox', { name: 'С' })).toHaveFocus();
	});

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

	it('shows the date fields and feedback for a reversed custom period', () => {
		render(ReportFilters, {
			view: { ...view, period: 'custom', from: '2026-11-25', to: '2026-11-01' },
			today,
			onchange: vi.fn()
		});
		expect(screen.getByRole('textbox', { name: 'С' })).toHaveValue('25.11.2026');
		expect(screen.getByRole('textbox', { name: 'По' })).toHaveAttribute('aria-invalid', 'true');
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
