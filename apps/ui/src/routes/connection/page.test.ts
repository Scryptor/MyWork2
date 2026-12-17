import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { ru } from '#lib/i18n/ru.js';
import { isTauri } from '#lib/platform/tauri.js';
import Connection from './+page.svelte';

const { goto, status, unlock } = vi.hoisted(() => ({
	goto: vi.fn(),
	status: vi.fn(),
	unlock: vi.fn()
}));
vi.mock('$app/navigation', () => ({ goto }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));
vi.mock('#lib/platform/tauri.js', () => ({ isTauri: vi.fn(() => true) }));
vi.mock('#lib/platform/app.js', () => ({
	desktopCommand: (command: string, request: unknown) =>
		command === 'network_status' ? status() : unlock(command, request)
}));

const client = { mode: 'client', address: '192.0.2.7:8443', code: 'ABCD' };
const toggle = 'Восстановить связь с VPS';
const open = async () => userEvent.click(await screen.findByRole('button', { name: toggle }));
const submit = async () => userEvent.click(screen.getByRole('button', { name: 'Войти по SSH' }));

beforeEach(() => {
	vi.resetAllMocks();
	status.mockResolvedValue({ ...client, vps_private: true, vps_owner: true });
});

it('получает статус один раз и предлагает восстановление только по запросу владельца', async () => {
	render(Connection);
	await screen.findByRole('button', { name: toggle });
	expect(status).toHaveBeenCalledTimes(1);
	expect(screen.queryByLabelText('Пароль SSH')).toBeNull();
	expect(unlock).not.toHaveBeenCalled();
	await open();
	await submit();
	expect(unlock).toHaveBeenCalledWith('vps_unlock', {
		password: null,
		passphrase: null,
		file: false,
		start: false,
		sudoPassword: null
	});
	await waitFor(() => expect(goto).toHaveBeenCalledWith('/orders', { replaceState: true }));
});

it.each([
	{ ...client },
	{ ...client, vps_private: false },
	{ ...client, vps_private: true, vps_owner: false },
	{ mode: 'local', problem: null, vps_private: true }
])('на обычном рабочем месте нет формы SSH', async (network) => {
	status.mockResolvedValue(network);
	render(Connection);
	await waitFor(() => expect(status).toHaveBeenCalledTimes(1));
	expect(screen.queryByRole('button', { name: toggle })).toBeNull();
	expect(unlock).not.toHaveBeenCalled();
});

it('браузер не вызывает команды подключения', () => {
	vi.mocked(isTauri).mockReturnValue(false);
	render(Connection);
	expect(screen.queryByRole('button', { name: toggle })).toBeNull();
	expect(status).not.toHaveBeenCalled();
	expect(unlock).not.toHaveBeenCalled();
});

it('вводит пароль однократно и не выводит текст ошибки SSH', async () => {
	unlock.mockRejectedValueOnce(new Error('secret example'));
	render(Connection);
	await open();
	await userEvent.click(screen.getByRole('radio', { name: 'Пароль' }));
	await userEvent.type(screen.getByLabelText('Пароль SSH'), 'example');
	await submit();
	expect(unlock).toHaveBeenCalledWith('vps_unlock', {
		password: 'example',
		passphrase: null,
		file: false,
		start: false,
		sudoPassword: null
	});
	expect(await screen.findByRole('alert')).toHaveTextContent(ru.vps.errors.unknown);
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	expect(goto).not.toHaveBeenCalled();
});

it.each([false, true])(
	'запрашивает фразу только для запертого ключа и не отправляет скрытый пароль, файл %s',
	async (file) => {
		unlock.mockRejectedValueOnce('key_locked');
		render(Connection);
		await open();
		await userEvent.click(screen.getByRole('radio', { name: 'Пароль' }));
		await userEvent.type(screen.getByLabelText('Пароль SSH'), 'discarded');
		await userEvent.click(
			screen.getByRole('radio', { name: file ? 'SSH-ключ' : 'Сохранённый вход' })
		);
		expect(screen.queryByLabelText(ru.vps.passphrase)).toBeNull();
		await submit();
		expect(unlock).toHaveBeenCalledWith('vps_unlock', {
			password: null,
			passphrase: null,
			file,
			start: false,
			sudoPassword: null
		});
		await userEvent.type(await screen.findByLabelText(ru.vps.passphrase), 'phrase');
		await submit();
		expect(unlock).toHaveBeenLastCalledWith('vps_unlock', {
			password: null,
			passphrase: 'phrase',
			file,
			start: false,
			sudoPassword: null
		});
		await waitFor(() => expect(goto).toHaveBeenCalledTimes(1));
	}
);

it('владелец с HTTPS может перейти на SSH, видит предупреждение о перезапуске', async () => {
	status.mockResolvedValue({ ...client, vps_private: false, vps_owner: true });
	render(Connection);
	await open();
	expect(screen.getByText(/переключится на SSH и перезапустится/)).toBeInTheDocument();
	await submit();
	expect(unlock).toHaveBeenCalledWith('vps_unlock', {
		password: null,
		passphrase: null,
		file: false,
		start: false,
		sudoPassword: null
	});
});

it('остановленный сервер запускается только после нового входа и явного действия', async () => {
	unlock.mockRejectedValueOnce('start_required').mockRejectedValueOnce('sudo_required');
	render(Connection);
	await open();
	await submit();
	const start = await screen.findByRole('button', { name: 'Запустить MyWork на VPS' });
	expect(start).toBeDisabled();
	expect(screen.queryByRole('radio', { name: 'Сохранённый вход' })).toBeNull();
	await userEvent.type(screen.getByLabelText('Пароль SSH'), 'example');
	await userEvent.click(start);
	expect(unlock).toHaveBeenLastCalledWith('vps_unlock', {
		password: 'example',
		passphrase: null,
		file: false,
		start: true,
		sudoPassword: null
	});
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	await userEvent.type(await screen.findByLabelText('Пароль sudo'), 'example2');
	await userEvent.type(screen.getByLabelText('Пароль SSH'), 'example');
	await userEvent.click(start);
	expect(unlock).toHaveBeenLastCalledWith('vps_unlock', {
		password: 'example',
		passphrase: null,
		file: false,
		start: true,
		sudoPassword: 'example2'
	});
	expect(screen.getByLabelText('Пароль sudo')).toHaveValue('');
	await waitFor(() => expect(goto).toHaveBeenCalledTimes(1));
});

it('журнал доступен при отказе подключения и без входа', async () => {
	status.mockRejectedValueOnce(new Error('Сервер недоступен'));
	render(Connection);
	await userEvent.click(screen.getByRole('button', { name: 'Журнал для поддержки' }));
	expect(await screen.findByRole('textbox', { name: 'Содержимое файла' })).toBeVisible();
});

it('при занятом порте после SSH не предлагает бросить базу или повторно запустить службу', async () => {
	unlock.mockRejectedValueOnce('start_required').mockRejectedValueOnce('occupied');
	render(Connection);
	await open();
	await submit();
	expect(screen.getByText(/сертификат.*HTTPS/i)).toBeVisible();
	await userEvent.type(screen.getByLabelText('Пароль SSH'), 'example');
	await userEvent.click(screen.getByRole('button', { name: 'Запустить MyWork на VPS' }));
	expect(await screen.findByRole('alert')).toHaveTextContent(/внутренний порт/i);
	expect(screen.queryByText(/свободный VPS/)).toBeNull();
	expect(screen.queryByRole('button', { name: 'Запустить MyWork на VPS' })).toBeNull();
});
