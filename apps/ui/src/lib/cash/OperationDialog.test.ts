import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { CashLine } from '$api/CashLine';
import OperationDialog from './OperationDialog.svelte';

vi.mock('#lib/app/context.svelte.js', () => ({ app: { activePoints: [], points: [] } }));

it('возврат сверх доступного называет предел', async () => {
	const source: CashLine = {
		id: 1,
		kind: 'payment',
		day: '2026-12-10',
		payment_time: null,
		created_at: '2026-12-10T12:15:00',
		point_id: 0,
		point: 'Без точки',
		target_point_id: null,
		target_point: null,
		method: 'cash',
		amount: 150000,
		category: '',
		contact: '',
		note: '',
		employee: '',
		received_by: '',
		order_id: 3,
		related_id: null,
		estimated: false,
		expected: null,
		counted: null,
		can_reverse: false,
		refundable: 100000
	};
	render(
		OperationDialog,
		{
			action: { kind: 'refund', point: 0, source },
			today: source.day,
			ondone: vi.fn(),
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	const field = screen.getByRole('textbox', { name: /Сумма/ });
	await userEvent.clear(field);
	await userEvent.type(field, '1500');
	await userEvent.tab();
	expect(field).toHaveAttribute('aria-invalid', 'true');
	expect(screen.getByText('Введите сумму до 1 000 ₽')).toBeVisible();
});
