import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
import { expect, it } from 'vitest';
import ReceiptsReport from './ReceiptsReport.svelte';

it('показывает фактический день и платежи с неизвестным способом оплаты', () => {
	const totals = { cash: 100, card: 200, transfer: 300, unknown: 450, total: 1050 };
	render(ReceiptsReport, { report: { days: [{ day: '2026-12-12', totals }], totals } });
	expect(screen.getByRole('columnheader', { name: 'Не указан' })).toBeInTheDocument();
	expect(screen.getByRole('row', { name: /12.12.2026/ })).toHaveTextContent('4,50 ₽');
	expect(screen.getByRole('row', { name: /^Итого/ })).toHaveTextContent('10,50 ₽');
});

it('открывает меню дня и итога по Shift+F10 с клавиатуры', async () => {
	const user = userEvent.setup();
	const totals = { cash: 100, card: 0, transfer: 0, unknown: 0, total: 100 };
	render(ReceiptsReport, { report: { days: [{ day: '2026-12-12', totals }], totals } });
	for (const name of [/12.12.2026/, /^Итого/]) {
		await user.tab();
		const row = screen.getByRole('row', { name });
		expect(row).toHaveFocus();
		await user.keyboard('{Shift>}{F10}{/Shift}');
		expect(menuRuntime.current?.anchor).toBe(row);
		menuRuntime.close();
	}
});
