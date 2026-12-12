import { afterEach, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { fakeDesktop, leaveDesktop } from '#lib/platform/fake-desktop.js';
import Login from '../../routes/login/+page.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (p: string) => '/' + p }));
vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/login') } }));

afterEach(leaveDesktop);

it('в браузере нет локального восстановления', () => {
	render(Login);
	expect(screen.queryByText('Не получается войти после переноса?')).toBeNull();
});

it('владельцу установки доступна инструкция без сброса паролей из окна входа', async () => {
	fakeDesktop();
	render(Login);
	await userEvent.click(screen.getByText('Не получается войти после переноса?'));
	expect(screen.getByText(/create-admin --login/)).toBeVisible();
	expect(screen.getByText(/закройте MyWork/i)).toBeVisible();
});
