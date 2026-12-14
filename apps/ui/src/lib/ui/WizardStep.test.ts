import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import WizardStep from './WizardStep.svelte';

it('announces progress and locks navigation while the step is running', async () => {
	const onback = vi.fn();
	const { rerender } = render(WizardStep, {
		step: 2,
		total: 3,
		title: 'Выберите адрес',
		hint: 'Адрес компьютера в вашей сети',
		onback,
		busy: true
	});
	expect(screen.getByRole('progressbar', { name: 'Шаг 2 из 3' })).toHaveAttribute(
		'aria-valuenow',
		'2'
	);
	expect(screen.getByText('Адрес компьютера в вашей сети')).toBeVisible();
	expect(screen.getByRole('button', { name: 'Назад' })).toBeDisabled();
	await rerender({ busy: false, title: 'Введите код', step: 3 });
	expect(screen.getByRole('heading', { name: 'Введите код' })).toHaveFocus();
	await userEvent.click(screen.getByRole('button', { name: 'Назад' }));
	expect(onback).toHaveBeenCalledOnce();
});
