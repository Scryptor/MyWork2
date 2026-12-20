import { render, screen } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { expect, it } from 'vitest';
import AdjustmentInput from './AdjustmentInput.svelte';

it('показывает ошибку скидки до повышения базовой цены', async () => {
	const { rerender } = render(
		AdjustmentInput,
		{
			label: 'Скидка',
			value: { amount: 50_000 },
			price: 30_000
		},
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.getByText(/Скидка больше базовой цены/)).toBeVisible();
	expect(screen.getByLabelText('Скидка')).toHaveAttribute('aria-invalid', 'true');
	await rerender({ price: 50_000 });
	expect(screen.queryByText(/Скидка больше базовой цены/)).toBeNull();
	expect(screen.getByLabelText('Скидка')).not.toHaveAttribute('aria-invalid');
});

it('не ограничивает срочность базовой ценой и сохраняет приоритет ошибки сервера', async () => {
	const { rerender } = render(
		AdjustmentInput,
		{
			label: 'За срочность',
			value: { amount: 50_000 },
			price: 30_000,
			urgency: true
		},
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.queryByText(/Скидка больше базовой цены/)).toBeNull();
	await rerender({ urgency: false, error: 'Ошибка сервера' });
	expect(screen.getByText('Ошибка сервера')).toBeVisible();
	expect(screen.queryByText(/Скидка больше базовой цены/)).toBeNull();
});
