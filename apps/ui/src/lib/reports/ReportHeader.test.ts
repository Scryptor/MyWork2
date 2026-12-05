import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import ReportHeader from './ReportHeader.svelte';

const rights = vi.hoisted(() => ({ export: true }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: (permission: string) => permission !== 'data_export' || rights.export }
}));

describe('ReportHeader', () => {
	it('shows the screen title and exports the current order report', async () => {
		rights.export = true;
		const onexport = vi.fn();
		render(ReportHeader, { orders: true, onexport });
		expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Отчёты');
		await userEvent.click(screen.getByRole('button', { name: 'В Excel' }));
		expect(onexport).toHaveBeenCalledOnce();
	});

	it.each([
		[false, true],
		[true, false]
	])('hides export for orders=%s, permission=%s', (orders, canExport) => {
		rights.export = canExport;
		render(ReportHeader, { orders, onexport: vi.fn() });
		expect(screen.queryByRole('button', { name: 'В Excel' })).toBeNull();
	});
});
