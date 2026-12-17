import { recordSupport, supportReport } from '#lib/support/journal.js';
import { ApiError } from '#lib/api/client.js';
import * as transport from '#lib/mobile/transport.js';
import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { clearToken, getToken, setToken } from '#lib/api/session.js';
import Pair from './+page.svelte';

const api = vi.hoisted(() => ({ redeemLogin: vi.fn() }));
vi.mock('$app/state', () => ({
	page: {
		get url() {
			return new URL(location.href);
		}
	}
}));
vi.mock('#lib/api/auth.js', () => ({ revokeToken: vi.fn() }));
const nav = vi.hoisted(() => ({ goto: vi.fn() }));
vi.mock('#lib/api/mobile.js', () => api);
vi.mock('$app/navigation', () => nav);
vi.mock('$app/paths', () => ({ resolve: (s: string) => '/' + s }));
const key = 'a3'.repeat(32);

async function renderPair() {
	render(Pair);
	// Первый импорт формы в CI может занять больше секунды. Заголовок есть и у страницы проверки.
	await screen.findByRole('heading', { level: 1 }, { timeout: 4000 });
}

afterEach(() => {
	vi.clearAllMocks();
	clearToken();
	history.replaceState(null, '', '/');
});
it('сохраняет отдельный вход и передаёт шесть цифр с нулями только по нажатию', async () => {
	history.replaceState(null, '', '/pair#' + key);
	api.redeemLogin.mockResolvedValue({ token: 'phone', user: { login: 'test', id: 10 } });
	await renderPair();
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
	await renderPair();
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '000001');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	await screen.findByText(/Не удалось войти/);

	recordSupport('qrIssued');
	const next = '2d'.repeat(32);
	history.replaceState(null, '', '/pair#' + next);
	window.dispatchEvent(new HashChangeEvent('hashchange'));
	const field = await screen.findByLabelText('Код с компьютера');
	expect(supportReport().text).not.toContain('Показан QR-код');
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
	await renderPair();
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '000000');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('новый QR-код');
	expect(getToken()).toBe('previous');
	expect(nav.goto).not.toHaveBeenCalled();
	expect(screen.queryByLabelText('Код с компьютера')).toBeNull();
});
it('перезагрузка после погашения ссылки ведёт к обычному входу', async () => {
	await renderPair();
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
	await renderPair();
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
		await renderPair();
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

it('проверяет доступность страницы без чтения сеанса, обмена QR и показа формы', async () => {
	setToken('previous', true, 12);
	const session = await import('#lib/api/session.js');
	const read = vi.spyOn(session, 'getToken');
	try {
		history.replaceState(null, '', '/pair?check=1#' + key);
		await renderPair();
		expect(await screen.findByRole('heading', { name: 'Страница открылась' })).toBeVisible();
		expect(location.hash).toBe('');
		expect(read).not.toHaveBeenCalled();
		expect(screen.queryByRole('textbox')).toBeNull();
		expect(screen.queryByRole('link')).toBeNull();
		expect(api.redeemLogin).not.toHaveBeenCalled();
		expect(nav.goto).not.toHaveBeenCalled();
	} finally {
		read.mockRestore();
	}
	expect(getToken()).toBe('previous');
});

it('при 429 подсказывает время ожидания и не повторяет обмен автоматически', async () => {
	history.replaceState(null, '', '/pair#' + key);
	api.redeemLogin.mockRejectedValueOnce(new ApiError(429, 'too_many_attempts', '', null));
	await renderPair();
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '000001');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Слишком много попыток');
	expect(screen.getByRole('button', { name: 'Журнал для поддержки' })).toBeEnabled();
	expect(api.redeemLogin).toHaveBeenCalledOnce();
});

it.each(['001 120', '001-120', '001—120'])(
	'принимает шесть цифр с разделителем %s и сохраняет начальные нули',
	async (value) => {
		history.replaceState(null, '', '/pair#' + key);
		api.redeemLogin.mockResolvedValue({ token: 'phone', user: { login: 'test', id: 10 } });
		await renderPair();
		await userEvent.type(await screen.findByLabelText('Код с компьютера'), value);
		await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
		expect(api.redeemLogin).toHaveBeenCalledExactlyOnceWith(key, '001120');
	}
);

it('при переходе по новому QR в той же вкладке сбрасывает неполный ввод', async () => {
	history.replaceState(null, '', '/pair#' + key);
	await renderPair();
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '001');
	history.replaceState(null, '', '/pair#' + '1d'.repeat(32));
	window.dispatchEvent(new HashChangeEvent('hashchange'));
	await waitFor(() => expect(screen.getByLabelText('Код с компьютера')).toHaveValue(''));
	expect(api.redeemLogin).not.toHaveBeenCalled();
});

it('повторное сканирование того же QR сбрасывает видимые цифры и кнопку', async () => {
	history.replaceState(null, '', '/pair#' + key);
	await renderPair();
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '001120');
	expect(screen.getByRole('button', { name: 'Войти' })).toBeEnabled();
	history.replaceState(null, '', '/pair#' + key);
	window.dispatchEvent(new HashChangeEvent('hashchange'));
	await waitFor(() => expect(screen.getByLabelText('Код с компьютера')).toHaveValue(''));
	expect(screen.getByRole('button', { name: 'Войти' })).toBeDisabled();
	expect(location.hash).toBe('');
	expect(api.redeemLogin).not.toHaveBeenCalled();
});

it('ответ на прежнее приглашение после нового сканирования не меняет сеанс', async () => {
	const old = Promise.withResolvers<{ token: string; user: { login: string; id: number } }>();
	api.redeemLogin.mockReturnValueOnce(old.promise);
	history.replaceState(null, '', '/pair#' + key);
	await renderPair();
	await userEvent.type(await screen.findByLabelText('Код с компьютера'), '001120');
	await userEvent.click(screen.getByRole('button', { name: 'Войти' }));
	history.replaceState(null, '', '/pair#' + '1d'.repeat(32));
	window.dispatchEvent(new HashChangeEvent('hashchange'));
	await waitFor(() => expect(screen.getByLabelText('Код с компьютера')).toHaveValue(''));
	old.resolve({ token: 'late', user: { login: 'test', id: 7 } });
	await old.promise;
	expect(getToken()).toBeNull();
	expect(nav.goto).not.toHaveBeenCalled();
	expect(screen.getByLabelText('Код с компьютера')).toBeEnabled();
});
