import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import Harness from './RadioListHarness.test-helper.svelte';

it('показывает группы по именам, сохраняет числовые ключи и не меняет соседнюю группу', async () => {
	render(Harness);
	const from = within(screen.getByRole('radiogroup', { name: 'Откуда' }));
	const to = within(screen.getByRole('radiogroup', { name: 'Куда' }));
	expect(from.getByRole('radio', { name: 'Центр' })).toBeChecked();
	await userEvent.click(from.getByRole('radio', { name: 'Север' }));
	expect(from.getByRole('radio', { name: 'Север' })).toBeChecked();
	expect(to.getByRole('radio', { name: 'Север' })).toBeChecked();
	expect(screen.getByText('2 → 2')).toBeVisible();
	await userEvent.click(to.getByRole('radio', { name: 'Центр' }));
	expect(screen.getByText('2 → 1')).toBeVisible();
});

it('блокирует все варианты только у отключённой группы', async () => {
	render(Harness, { disabled: true });
	const from = within(screen.getByRole('radiogroup', { name: 'Откуда' }));
	for (const radio of from.getAllByRole('radio')) expect(radio).toBeDisabled();
	await userEvent.click(from.getByRole('radio', { name: 'Север' }));
	expect(screen.getByText('1 → 2')).toBeVisible();
	const to = within(screen.getByRole('radiogroup', { name: 'Куда' }));
	expect(to.getByRole('radio', { name: 'Центр' })).toBeEnabled();
});
