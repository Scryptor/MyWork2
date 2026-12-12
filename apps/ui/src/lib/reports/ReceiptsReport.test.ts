import { render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import ReceiptsReport from './ReceiptsReport.svelte';

it('показывает фактический день и платежи с неизвестным способом оплаты', () => {
	const totals = { cash: 100, card: 200, transfer: 300, unknown: 450, total: 1050 };
	render(ReceiptsReport, { report: { days: [{ day: '2026-12-12', totals }], totals } });
	expect(screen.getByRole('columnheader', { name: 'Не указан' })).toBeInTheDocument();
	expect(screen.getByRole('row', { name: /12.12.2026/ })).toHaveTextContent('4,50 ₽');
	expect(screen.getByRole('row', { name: /^Итого/ })).toHaveTextContent('10,50 ₽');
});
