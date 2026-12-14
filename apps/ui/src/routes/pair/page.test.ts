import * as transport from '#lib/mobile/transport.js';
import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { clearToken, getToken, setToken } from '#lib/api/session.js';
import Pair from './+page.svelte';

const api = vi.hoisted(() => ({ redeemLogin: vi.fn() }));
vi.mock('#lib/api/auth.js', () => ({ revokeToken: vi.fn() }));
const nav = vi.hoisted(() => ({ goto: vi.fn() }));
vi.mock('#lib/api/mobile.js', () => api);
vi.mock('$app/navigation', () => nav);
vi.mock('$app/paths', () => ({ resolve: (s: string) => '/' + s }));
const key = 'a3'.repeat(32);
afterEach(() => {
	vi.clearAllMocks();
	clearToken();
	history.replaceState(null, '', '/');
});
it('сохраняет отдельный вход и передаёт шесть цифр с нулями только по нажатию', async () => {
	history.replaceState(null, '', '/pair#' + key);
	api.redeemLogin.mockResolvedValue({ token: 'phone', user: { login: 'test', id: 10 } });
	render(Pair);
	const field = await screen.findByLabelText('Код с компьютера');
	expect(location.hash).toBe('');
	expect(api.redeemLogin).not.toHaveBeenCalled();
	const button = screen.getByRole('button', { name: 'Войти' });
	await userEvent.type(field, '00112');
	expect(button).toBeDisabled();
	await userEvent.type(field, '0');
	await userEvent.click(button);
	await waitFor(() => expect(nav.goto).toHaveBeenCalledWith('/orders', { replaceState: true }));
	expect(api.redeemLogin).toHaveBeenCalledWith(key, '001120');
	expect(getToken()).toBe('phone');
	expect(JSON.parse(localStorage.getItem('mw.session')!)).toEqual({ token: 'phone', user_id: 10 });
});
it('после ошибки открывает новый QR в той же вкладке и снова ждёт ввод PIN', async () => {
	history.replaceState(null, '', '/pair#' + key);
	api.redeemLogin.mockRejectedValueOnce(new Error('unauthorized'));
	render(Pair);
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '000001');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	await screen.findByText(/Не удалось войти/);

	const next = '2d'.repeat(32);
	history.replaceState(null, '', '/pair#' + next);
	window.dispatchEvent(new HashChangeEvent('hashchange'));
	const field = await screen.findByLabelText('Код с компьютера');
	expect(location.hash).toBe('');
	expect(field).toHaveValue('');
	expect(api.redeemLogin).toHaveBeenCalledOnce();
	api.redeemLogin.mockResolvedValueOnce({ token: 'new-phone', user: { login: 'test', id: 10 } });
	await userEvent.type(field, '100002');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	await waitFor(() => expect(getToken()).toBe('new-phone'));
	expect(api.redeemLogin).toHaveBeenLastCalledWith(next, '100002');
});

it('отказ не отменяет прежний вход и предлагает получить новый QR', async () => {
	setToken('previous', false, 2);
	history.replaceState(null, '', '/pair#' + key);
	api.redeemLogin.mockRejectedValue(new Error('unauthorized'));
	render(Pair);
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '000000');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('новый QR-код');
	expect(getToken()).toBe('previous');
	expect(nav.goto).not.toHaveBeenCalled();
	expect(screen.queryByLabelText('Код с компьютера')).toBeNull();
});
it('перезагрузка после погашения ссылки ведёт к обычному входу', async () => {
	render(Pair);
	expect(await screen.findByRole('link', { name: 'Войти по паролю' })).toHaveAttribute(
		'href',
		'/login'
	);
	expect(api.redeemLogin).not.toHaveBeenCalled();
});
it('при замене сохранённого входа на временный выход не возвращает предыдущий сеанс', async () => {
	setToken('previous', true, 10);
	history.replaceState(null, '', '/pair#' + key);
	api.redeemLogin.mockResolvedValue({ token: 'new-tab', user: { login: 'test', id: 10 } });
	render(Pair);
	expect(await screen.findByText(/уже есть сохранённый вход/)).toBeVisible();
	expect(screen.getByRole('checkbox')).not.toBeChecked();
	await userEvent.type(screen.getByLabelText('Код с компьютера'), '000001');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	await waitFor(() => expect(getToken()).toBe('new-tab'));
	clearToken();
	expect(localStorage.getItem('mw.session')).toBeNull();
	expect(sessionStorage.getItem('mw.session')).toBeNull();
});

it('на сетевом HTTP отдельный вход по коду по умолчанию живёт только во вкладке', async () => {
	const plain = vi.spyOn(transport, 'plainNetwork').mockReturnValue(true);
	try {
		history.replaceState(null, '', '/pair#' + key);
		api.redeemLogin.mockResolvedValue({ token: 'lan', user: { login: 'test', id: 10 } });
		render(Pair);
		await userEvent.type(await screen.findByLabelText('Код с компьютера'), '012345');
		expect(screen.getByText(/без шифрования/)).toBeVisible();
		expect(screen.getByRole('checkbox')).not.toBeChecked();
		await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
		await waitFor(() => expect(getToken()).toBe('lan'));
		expect(localStorage.getItem('mw.session')).toBeNull();
		expect(JSON.parse(sessionStorage.getItem('mw.session')!).token).toBe('lan');
	} finally {
		plain.mockRestore();
	}
});
