import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { changePassword } from '#lib/api/auth.js';
import { ApiError } from '#lib/api/client.js';
import { ru } from '#lib/i18n/ru.js';
import ChangePasswordDialog from './ChangePasswordDialog.svelte';

vi.mock('#lib/api/auth.js', () => ({ changePassword: vi.fn() }));
beforeEach(() => vi.resetAllMocks());

async function submit(allowed: boolean) {
	const onchanged = vi.fn();
	const onbeforechange = vi.fn(async () => allowed);
	const ui = userEvent.setup();
	render(ChangePasswordDialog, { open: true, onbeforechange, onchanged });
	const cancel = screen.getByRole('button', { name: 'Отмена' });
	const close = screen.getByRole('button', { name: 'Закрыть' });
	await ui.type(screen.getByLabelText(/^Текущий пароль/), 'before');
	await ui.type(screen.getByLabelText(/^Новый пароль/), 'after');
	await ui.type(screen.getByLabelText(/^Повторите новый пароль/), 'after');
	await ui.click(screen.getByRole('button', { name: /^Сменить пароль/ }));
	return { cancel, close, ui, onchanged, onbeforechange };
}

it('отказ от потери правок оставляет заполненную форму без запроса', async () => {
	const { cancel, onchanged, onbeforechange } = await submit(false);
	expect(changePassword).not.toHaveBeenCalled();
	expect(onbeforechange).toHaveBeenCalledOnce();
	expect(onchanged).not.toHaveBeenCalled();
	expect(cancel).toBeEnabled();
	expect(screen.getByLabelText(/^Новый пароль/)).toHaveValue('after');
});

it('до ответа на смену пароля нельзя закрыть окно, после отказа видна ошибка', async () => {
	const request = Promise.withResolvers<void>();
	vi.mocked(changePassword).mockReturnValue(request.promise);
	const { cancel, close, ui } = await submit(true);
	expect(changePassword).toHaveBeenCalledOnce();
	expect(cancel).toBeDisabled();
	expect(close).toBeDisabled();
	await ui.keyboard('{Escape}');
	expect(screen.getByRole('dialog')).toBeVisible();
	request.reject(new ApiError(0, 'network', ru.api.offline, null));
	await waitFor(() => expect(cancel).toBeEnabled());
	expect(close).toBeEnabled();
	expect(screen.getByRole('alert')).toHaveTextContent(ru.api.offline);
});
