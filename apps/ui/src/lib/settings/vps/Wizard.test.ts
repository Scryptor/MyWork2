import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession, trackQueue } from '#lib/app/session-reset.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import Wizard from './Wizard.svelte';

const target = { ip: '203.0.113.42', port: 22, login: 'test-user' };
const operationId = 'synthetic-id';
const token = 'test-session';
const proof = { operation_id: operationId, fingerprint: 'SHA256:synthetic', known: false };
const report = { system: 'Ubuntu 24.04', free_bytes: 4096, transfer_bytes: 2048, remembered: true };
const commands: [string, unknown][] = [];
const probe = vi.fn();
const check = vi.fn();
const key = vi.fn();
const keys = vi.fn();
const install = vi.fn();
const cancel = vi.fn();
const oncancel = vi.fn();

beforeEach(() => {
	vi.resetAllMocks();
	commands.length = 0;
	setToken(token, false, 1);
	mockIPC((name, args) => {
		commands.push([name, args]);
		switch (name) {
			case 'vps_probe':
				return probe();
			case 'vps_check':
				return check();
			case 'vps_choose_key':
				return key();
			case 'vps_keys':
				return keys();
			case 'vps_install':
				return install();
			case 'vps_cancel':
				return cancel();
			default:
				throw new Error(name);
		}
	});
	probe.mockResolvedValue(proof);
	check.mockResolvedValue(report);
	key.mockResolvedValue('id_ed25519');
	keys.mockResolvedValue([]);
	install.mockResolvedValue({
		operation_id: operationId,
		stage: 'paused',
		ip: target.ip,
		remembered: true,
		published: false
	});
	cancel.mockResolvedValue(null);
});

afterEach(() => {
	clearToken();
	leaveDesktop();
});

const button = (name: string) => screen.getByRole('button', { name });
const click = async (name: string) => fireEvent.click(await screen.findByRole('button', { name }));
const fill = (name: string, value: string) =>
	fireEvent.input(screen.getByLabelText(name), { target: { value } });
const address = async () => {
	await fill('IP сервера', target.ip);
	await click('Далее');
};
const enter = async () => {
	await address();
	await fill('Логин SSH', target.login);
	await fill('Пароль SSH', 'test-ssh');
};
const verify = 'Проверить сервер';
const move = 'Перенести и подключиться';
const confirm = 'Отпечаток совпадает';
async function toReport() {
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await click(confirm);
	await screen.findByText(report.system);
}

it('отдельно запрашивает IP из панели хостинга и не отправляет данные до проверки', async () => {
	render(Wizard, { oncancel });
	expect(screen.getByText('Шаг 1 из 4')).toBeVisible();
	expect(screen.getByText(/в панели хостинга/i)).toBeVisible();
	expect(screen.getByText(/IPv4/)).toBeVisible();
	expect(screen.queryByLabelText('Логин SSH')).toBeNull();
	expect(button('Далее')).toBeDisabled();
	await fill('IP сервера', 'https://server.example');
	expect(button('Далее')).toBeDisabled();
	await enter();
	expect(screen.getByText('Шаг 2 из 4')).toBeVisible();
	expect(screen.getByLabelText('IP сервера')).toHaveAttribute('readonly');
	expect(screen.getByText(/SSH.*управления сервером/)).toBeVisible();
	expect(screen.getByText(/приглашение/)).toBeVisible();
	await fireEvent.click(screen.getByRole('checkbox', { name: /Сразу разрешить/ }));
	expect(screen.getByText(/Пока доступ будет только/)).toBeVisible();
	await click('Назад');
	expect(screen.getByLabelText('IP сервера')).toHaveValue(target.ip);
	await click('Далее');
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	expect(screen.getByRole('checkbox', { name: /Сразу разрешить/ })).not.toBeChecked();
	expect(commands).toEqual([]);
});

it('password_is_default — до сверки ключа не отправляет пароль, проверка ничего не устанавливает', async () => {
	render(Wizard, { oncancel });
	await enter();
	expect(screen.getByRole('radio', { name: 'Пароль' })).toBeChecked();
	expect(screen.getByRole('checkbox', { name: /Запомнить доступ/ })).toBeChecked();
	expect(screen.getByRole('checkbox', { name: /Сразу разрешить/ })).toBeChecked();
	expect(commands).toEqual([]);
	await click(verify);
	expect(await screen.findByText(proof.fingerprint)).toBeVisible();
	expect(screen.getByText('Шаг 3 из 4')).toBeVisible();
	expect(screen.getByText(/всю строку/)).toBeVisible();
	expect(screen.getByText(/поддержк.*хостинга/)).toBeVisible();
	expect(screen.queryByLabelText('Пароль SSH')).toBeNull();
	expect(screen.queryByRole('button', { name: move })).toBeNull();
	expect(commands).toEqual([
		[
			'vps_probe',
			{
				supportId: expect.stringMatching(/^[a-f0-9]{32}$/),
				token,
				target,
				transfer: true,
				publish: true
			}
		]
	]);
	await click(confirm);
	expect(await screen.findByText(report.system)).toBeVisible();
	expect(screen.getByText('Шаг 4 из 4')).toBeVisible();
	expect(screen.getByText(/резервную копию/)).toBeVisible();
	expect(screen.getByText('Примерно к переносу')).toBeVisible();
	expect(screen.getByText('2 КБ')).toBeVisible();
	expect(screen.getByText(/Закончите текущую работу/)).toBeVisible();
	expect(commands[1]).toEqual([
		'vps_check',
		{
			token,
			operationId,
			credential: { method: 'password', password: 'test-ssh' },
			remember: true,
			managedKey: false,
			sudoPassword: null
		}
	]);
	expect(install).not.toHaveBeenCalled();
	await click('Отмена');
	await waitFor(() => expect(oncancel).toHaveBeenCalledOnce());
	expect(commands.at(-1)).toEqual(['vps_cancel', { token, operationId }]);
});

it('current_workshop_moves_without_file_picker — передаёт только проверенную операцию после явного согласия', async () => {
	await toReport();
	await click(move);
	await waitFor(() => expect(install).toHaveBeenCalledOnce());
	expect(commands.at(-1)).toEqual(['vps_install', { token, operationId, owner: null }]);
	expect(key).not.toHaveBeenCalled();
});

it('не переходит к установке, пока не закончено сохранение местных правок', async () => {
	await toReport();
	const release = trackQueue({ unsaved: () => true, flush: async () => false, discard: vi.fn() });
	try {
		await click(move);
		expect(await screen.findByRole('alert')).toHaveTextContent(/сохранить все изменения/);
		expect(install).not.toHaveBeenCalled();
	} finally {
		release();
	}
});

it('editing_target_invalidates_report — смена адреса, порта или логина требует новой сверки', async () => {
	await toReport();
	await click('Изменить подключение');
	await waitFor(() => expect(screen.queryByText(report.system)).toBeNull());
	await fill('IP сервера', '203.0.113.9');
	await click('Далее');
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	await fill('Логин SSH', 'other-user');
	await click('Дополнительные настройки');
	await fill('Порт SSH', '2222');
	await fill('Пароль SSH', 'test-next');
	await click(verify);
	expect(await screen.findByText(proof.fingerprint)).toBeVisible();
	expect(commands.at(-1)).toEqual([
		'vps_probe',
		{
			supportId: expect.stringMatching(/^[a-f0-9]{32}$/),
			token,
			target: { ip: '203.0.113.9', port: 2222, login: 'other-user' },
			transfer: true,
			publish: true
		}
	]);
	expect(install).not.toHaveBeenCalled();
});

it('после ошибки отмены не даёт изменить адрес действующей операции', async () => {
	cancel.mockRejectedValueOnce('retry');
	await toReport();
	await click('Изменить подключение');
	expect(await screen.findByRole('alert')).toBeVisible();
	expect(screen.getByText('Шаг 4 из 4')).toBeVisible();
	expect(screen.queryByLabelText('IP сервера')).toBeNull();
	await click('Изменить подключение');
	expect(await screen.findByText('Шаг 1 из 4')).toBeVisible();
	expect(screen.getByLabelText('IP сервера')).toHaveValue(target.ip);
	expect(probe).toHaveBeenCalledOnce();
});

it('для сохранённого сервера показывает только вход и проверку доступа', async () => {
	const profile = {
		operation_id: operationId,
		ip: target.ip,
		stage: 'ready' as const,
		remembered: false,
		published: false
	};
	const onconfigured = vi.fn();
	check.mockResolvedValueOnce({ ...report, status: profile });
	render(Wizard, { oncancel, profile, onconfigured });
	expect(screen.getByText('Шаг 1 из 2')).toBeVisible();
	expect(screen.getByLabelText('IP сервера')).toHaveAttribute('readonly');
	expect(screen.queryByRole('checkbox', { name: /Сразу разрешить/ })).toBeNull();
	await fill('Логин SSH', target.login);
	await fill('Пароль SSH', 'test-ssh');
	await click('Проверить подключение SSH');
	expect(await screen.findByText('Шаг 2 из 2')).toBeVisible();
	await click(confirm);
	await waitFor(() => expect(onconfigured).toHaveBeenCalledWith(profile));
	expect(install).not.toHaveBeenCalled();
});

it('проверяет реквизиты локально и очищает скрытый пароль при смене способа', async () => {
	render(Wizard, { oncancel });
	await enter();
	await fireEvent.click(screen.getByRole('radio', { name: 'SSH-ключ' }));
	expect(screen.queryByLabelText('Пароль SSH')).toBeNull();
	await fireEvent.click(screen.getByRole('radio', { name: 'Пароль' }));
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	await fill('Пароль SSH', 'test');
	await click('Дополнительные настройки');
	await fill('Порт SSH', '65536');
	expect(button(verify)).toBeDisabled();
	expect(commands).toEqual([]);
});

it('key_only_host_never_gets_password — открытый файл отклонён, зашифрованный ключ запрашивает отдельную фразу', async () => {
	probe.mockResolvedValue({ ...proof, key_only: true });
	key.mockRejectedValueOnce('key_public');
	check.mockRejectedValueOnce('key_locked');
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	expect(await screen.findByText(/принимает вход по ключу/)).toBeVisible();
	await click('Выбрать SSH-ключ');
	expect(await screen.findByRole('alert')).toHaveTextContent('.pub');
	await click('Выбрать SSH-ключ');
	expect(await screen.findByText('id_ed25519')).toBeVisible();
	await click(confirm);
	await screen.findByLabelText('Фраза для разблокировки ключа');
	await fill('Фраза для разблокировки ключа', 'test-phrase');
	await click('Проверить снова');
	expect(await screen.findByText(report.system)).toBeVisible();
	expect(JSON.stringify(commands)).not.toContain('test-ssh');
	expect(JSON.stringify(commands)).not.toContain('id_ed25519');
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ token, operationId, credential: { method: 'key_file', passphrase: 'test-phrase' } }
	]);
});

it('при недоступном агенте сохраняет выбор файла и не перебирает остальные ключи', async () => {
	keys.mockRejectedValueOnce('agent_unavailable').mockResolvedValue(['SHA256:one', 'SHA256:two']);
	render(Wizard, { oncancel });
	await enter();
	await fireEvent.click(screen.getByRole('radio', { name: 'SSH-ключ' }));
	await click('Проверить адрес');
	await click('Ключ из SSH-агента');
	expect(await screen.findByRole('alert')).toHaveTextContent(/SSH-агент/);
	expect(button('Выбрать SSH-ключ')).toBeEnabled();
	await click('Ключ из SSH-агента');
	await click('SHA256:two');
	await click(confirm);
	await screen.findByText(report.system);
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ credential: { method: 'agent', fingerprint: 'SHA256:two' } }
	]);
	expect(check).toHaveBeenCalledOnce();
});

it('запрашивает sudo отдельно и различает отказ в правах и ошибку SSH', async () => {
	probe.mockResolvedValue({ ...proof, known: true });
	check.mockRejectedValueOnce('sudo_required').mockRejectedValueOnce('sudo_denied');
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await screen.findByLabelText('Пароль sudo');
	await fill('Пароль sudo', 'test-sudo');
	await click('Проверить снова');
	expect(await screen.findByRole('alert')).toHaveTextContent(/правом sudo/);
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ credential: { method: 'password', password: 'test-ssh' }, sudoPassword: 'test-sudo' }
	]);
	expect(install).not.toHaveBeenCalled();
});

it('после отказа sudo с паролем SSH предлагает ввести отдельный пароль', async () => {
	probe.mockResolvedValue({ ...proof, known: true });
	check.mockRejectedValueOnce('sudo_denied');
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	expect(await screen.findByLabelText('Пароль sudo')).toHaveValue('');
	expect(button('Проверить снова')).toBeDisabled();
	await fill('Пароль sudo', 'separate-sudo');
	await click('Проверить снова');
	expect(await screen.findByText(report.system)).toBeVisible();
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ credential: { method: 'password', password: 'test-ssh' }, sudoPassword: 'separate-sudo' }
	]);
});

it('не раскрывает сырой текст ошибки и не пытается повторно войти', async () => {
	check.mockRejectedValue('term test-ssh /private/file');
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await click(confirm);
	expect(await screen.findByRole('alert')).not.toHaveTextContent('test-ssh');
	expect(check).toHaveBeenCalledOnce();
	expect(install).not.toHaveBeenCalled();
});

it('после выхода не отправляет пароль даже при запоздалом подтверждении знакомого сервера', async () => {
	const pending = Promise.withResolvers<typeof proof>();
	probe.mockReturnValue(pending.promise);
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await waitFor(() => expect(probe).toHaveBeenCalledOnce());
	resetSession();
	clearToken();
	pending.resolve({ ...proof, known: true });
	await pending.promise;
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(check).not.toHaveBeenCalled();
});

it('при первом запуске создаёт отдельную учётную запись MyWork без переноса и токена', async () => {
	render(Wizard, { oncancel, firstRun: true });
	await enter();
	await fireEvent.click(screen.getByRole('checkbox', { name: /Сразу разрешить/ }));
	await click('Проверить сервер');
	await click(confirm);
	await screen.findByText(report.system);
	expect(screen.getByText(/часовой пояс.*заказ/i)).toBeVisible();
	expect(commands[0]).toEqual([
		'vps_probe',
		{
			supportId: expect.stringMatching(/^[a-f0-9]{32}$/),
			token: null,
			target,
			transfer: false,
			publish: false
		}
	]);
	expect(button('Установить')).toBeDisabled();
	await fill('Логин владельца MyWork', 'owner');
	await fill('Пароль MyWork', 'test-workshop');
	await click('Установить');
	await waitFor(() => expect(install).toHaveBeenCalledOnce());
	expect(commands.at(-1)).toEqual([
		'vps_install',
		{
			token: null,
			operationId,
			owner: {
				login: 'owner',
				password: 'test-workshop',
				timezone: Intl.DateTimeFormat().resolvedOptions().timeZone
			}
		}
	]);
});

it('для защищённого сохранённого ключа запрашивает фразу только при необходимости', async () => {
	probe.mockResolvedValue({ ...proof, known: true, remembered: true });
	check.mockRejectedValueOnce('key_locked');
	render(Wizard, { oncancel });
	await address();
	await fill('Логин SSH', target.login);
	await click(verify);
	expect(
		await screen.findByRole('checkbox', { name: 'Войти с сохранёнными данными' })
	).toBeChecked();
	await click('Проверить сервер');
	const phrase = await screen.findByLabelText('Фраза для разблокировки ключа');
	await fireEvent.input(phrase, { target: { value: 'test-phrase' } });
	await click('Проверить снова');
	await screen.findByText(report.system);
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ credential: { method: 'saved', passphrase: 'test-phrase' } }
	]);
});

it('при обрыве во время установки запрашивает результат той же операции без повторной установки', async () => {
	await toReport();
	install.mockRejectedValue('retry');
	mockIPC((name, args) => {
		commands.push([name, args]);
		if (name === 'vps_install') return install();
		if (name === 'vps_status')
			return {
				operation_id: operationId,
				stage: 'paused',
				ip: target.ip,
				remembered: true,
				published: false
			};
		throw new Error(name);
	});
	await click(move);
	expect(await screen.findByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
	expect(install).toHaveBeenCalledOnce();
	expect(commands.at(-1)).toEqual(['vps_status', { token }]);
});

it('после отказа ключа освобождает его фразу при смене способа', async () => {
	probe.mockResolvedValue({ ...proof, known: true, remembered: true });
	check.mockRejectedValueOnce('key_locked');
	render(Wizard, { oncancel });
	await address();
	await fill('Логин SSH', target.login);
	await click(verify);
	await screen.findByRole('checkbox', { name: 'Войти с сохранёнными данными' });
	await click('Проверить сервер');
	const phrase = await screen.findByLabelText('Фраза для разблокировки ключа');
	await fireEvent.input(phrase, { target: { value: 'test-phrase' } });
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Войти с сохранёнными данными' }));
	expect(screen.queryByLabelText('Фраза для разблокировки ключа')).toBeNull();
	await fill('Пароль SSH', 'test-password');
	await click('Проверить сервер');
	await screen.findByText(report.system);
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ credential: { method: 'password', password: 'test-password' } }
	]);
});

it('не отправляет короткий пароль администратора при первой установке', async () => {
	render(Wizard, { oncancel, firstRun: true });
	await enter();
	await click('Проверить сервер');
	await click(confirm);
	await screen.findByText(report.system);
	await fill('Логин владельца MyWork', 'owner');
	await fill('Пароль MyWork', '123');
	expect(button('Установить')).toBeDisabled();
});

it('после отказа SSH снова показывает пустое поле пароля, не запрашивая повторную сверку ключа', async () => {
	check.mockRejectedValueOnce('password_rejected');
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await click(confirm);
	expect(await screen.findByLabelText('Пароль SSH')).toHaveValue('');
	expect(screen.queryByText(proof.fingerprint)).toBeNull();
	await fill('Пароль SSH', 'test-next');
	await click('Проверить снова');
	expect(await screen.findByText(report.system)).toBeVisible();
	expect(probe).toHaveBeenCalledOnce();
});

it.each([
	['host_changed', 'Ключ сервера изменился'],
	['ssh_unreachable', 'Проверьте адрес и порт']
] as const)(
	'при отказе SSH %s до входа не передаёт пароль и не повторяет попытку',
	async (code, message) => {
		probe.mockRejectedValue(code);
		render(Wizard, { oncancel });
		await enter();
		await click(verify);
		expect(await screen.findByRole('alert')).toHaveTextContent(message);
		expect(screen.getByRole('alert')).not.toHaveTextContent(code);
		if (code === 'host_changed') expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
		expect(probe).toHaveBeenCalledOnce();
		expect(check).not.toHaveBeenCalled();
		expect(install).not.toHaveBeenCalled();
	}
);
