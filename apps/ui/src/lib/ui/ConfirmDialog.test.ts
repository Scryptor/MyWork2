import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import ConfirmDialog from './ConfirmDialog.svelte';

it('подтверждение ждёт результата, повторный клик и отмена не прерывают запрос', async () => {
	const pending = Promise.withResolvers<void>();
	const onconfirm = vi.fn(() => pending.promise);
	render(ConfirmDialog, {
		open: true,
		title: 'Удалить запись',
		description: 'Восстановить запись не получится',
		confirmLabel: 'Удалить',
		onconfirm
	});
	const confirm = await screen.findByRole('button', { name: 'Удалить' });
	await userEvent.click(confirm);
	expect(confirm).toHaveAttribute('aria-busy', 'true');
	expect(screen.getByRole('button', { name: 'Отмена' })).toBeDisabled();
	await userEvent.click(confirm);
	expect(onconfirm).toHaveBeenCalledOnce();
	expect(screen.getByRole('alertdialog')).toBeVisible();
	pending.resolve();
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
});
