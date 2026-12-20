import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession, trackQueue } from '#lib/app/session-reset.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { snapshot } from '#lib/support/journal.js';
import Wizard from './Wizard.svelte';

const target = { ip: '203.0.113.42', port: 22, login: 'test-user' };
const operationId = 'synthetic-id';
const token = 'test-session';
const proof = { operation_id: operationId, fingerprint: 'SHA256:synthetic', known: false };
const inspection = {
	version: 1,
	checked_at: 1700000000,
	docker: 'compatible',
	docker_setup: null,
	engine_version: '29.0.0',
	compose_version: '2.40.0',
	running: 3,
	stopped: 2,
	services: [
		{ port: 80, name: 'caddy' },
		{ port: 443, name: 'caddy' },
		{ port: 8443, name: null }
	],
	services_status: 'checked',
	addresses: [
		{ address: '192.168.10.15', network: '192.168.10.0/24' },
		{ address: target.ip, network: '203.0.113.0/24' }
	],
	addresses_known: true,
	http_port: 8080,
	https_port: 18443,
	proxy: 'none',
	ufw: 'inactive'
};
const review_id = 'b'.repeat(32);
const report = {
	inspection,
	actions: ['install', 'publish'],
	review_id,
	support_id: 'a'.repeat(32),
	problem: null,
	issue: null,
	status: null,
	system: 'Ubuntu 24.04',
	free_bytes: 4096,
	transfer_bytes: 2048,
	remembered: true
};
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

it('возвращает отменённую установку того же сервера к шагу продолжения', async () => {
	const onconfigured = vi.fn();
	const status = {
		operation_id: operationId,
		stage: 'paused',
		ip: target.ip,
		remembered: true,
		published: false
	};
	probe.mockResolvedValue({ ...proof, known: true });
	check.mockResolvedValue({ ...report, status, review_id: null, actions: [] });
	render(Wizard, { oncancel, onconfigured });
	await enter();
	await click(verify);
	expect(await screen.findByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
	expect(onconfigured).toHaveBeenCalledExactlyOnceWith(status);
	expect(install).not.toHaveBeenCalled();
});

it('ждёт сверки нового ключа на том же IP перед отправкой пароля', async () => {
	probe.mockResolvedValue({ ...proof, previous_fingerprint: 'SHA256:previous' });
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	expect(await screen.findByText('SHA256:previous')).toBeVisible();
	expect(screen.getByText(proof.fingerprint)).toBeVisible();
	expect(button(confirm)).toBeDisabled();
	expect(check).not.toHaveBeenCalled();
	await fireEvent.click(screen.getByRole('checkbox', { name: /Я сверил новый ключ/ }));
	expect(button(confirm)).toBeEnabled();
	await click(confirm);
	await screen.findByText(report.system);
	expect(check).toHaveBeenCalledOnce();
});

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
	await click('Назад');
	expect(screen.getByLabelText('IP сервера')).toHaveValue(target.ip);
	await click('Далее');
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	expect(screen.queryByRole('checkbox', { name: /Сразу разрешить/ })).toBeNull();
	expect(commands).toEqual([]);
});

it('password_is_default — до сверки ключа не отправляет пароль, проверка ничего не устанавливает', async () => {
	render(Wizard, { oncancel });
	await enter();
	expect(screen.getByRole('radio', { name: 'Пароль' })).toBeChecked();
	expect(screen.getByRole('checkbox', { name: /Запомнить доступ/ })).toBeChecked();
	expect(screen.queryByRole('checkbox', { name: /Сразу разрешить/ })).toBeNull();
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
				publish: false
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
			supportId: expect.stringMatching(/^[a-f0-9]{32}$/),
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
	expect(commands.at(-1)).toEqual([
		'vps_install',
		{ token, operationId, owner: null, approval: { review_id, install_docker: false, https: null } }
	]);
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
			publish: false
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

it('закрывает вход в действующую мастерскую без связи', async () => {
	const profile = {
		operation_id: operationId,
		ip: target.ip,
		stage: 'ready' as const,
		remembered: false,
		published: false
	};
	cancel.mockRejectedValueOnce('needs_connection');
	render(Wizard, { oncancel, profile });
	await fill('Логин SSH', target.login);
	await fill('Пароль SSH', 'test-ssh');
	await click('Проверить подключение SSH');
	await screen.findByText('Шаг 2 из 2');
	await click('Отмена');
	await waitFor(() => expect(oncancel).toHaveBeenCalledOnce());
	expect(cancel).toHaveBeenCalledOnce();
	expect(snapshot().entries.some((e) => e.failed && e.message.includes('закрыть черновик'))).toBe(
		true
	);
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

it('после входа по ключу просит sudo по требованию сервера и запоминает только с отдельного согласия', async () => {
	check.mockRejectedValueOnce('sudo_required');
	render(Wizard, { oncancel });
	await enter();
	await fireEvent.click(screen.getByRole('radio', { name: 'SSH-ключ' }));
	expect(screen.getByText(/сервер может запросить пароль sudo/i)).toBeVisible();
	expect(screen.queryByLabelText('Пароль sudo')).toBeNull();
	await click('Проверить адрес');
	await click('Выбрать SSH-ключ');
	await screen.findByText('id_ed25519');
	await click(confirm);
	const consent = await screen.findByRole('checkbox', { name: /Запомнить пароль sudo/ });
	expect(consent).not.toBeChecked();
	expect(screen.getByText(/Вход по SSH выполнен/)).toBeVisible();
	expect(commands.at(-1)?.[1]).not.toHaveProperty('rememberSudo');
	await fill('Пароль sudo', 'demo-admin');
	await fireEvent.click(consent);
	await click('Проверить снова');
	expect(await screen.findByText(report.system)).toBeVisible();
	expect(screen.getByText(/сохранит доступ.*подтверждения установки/i)).toBeVisible();
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{
			credential: { method: 'key_file', passphrase: null },
			remember: true,
			rememberSudo: true,
			sudoPassword: 'demo-admin'
		}
	]);
	const journal = JSON.stringify(snapshot().entries);
	expect(journal).toContain('rememberSudo=true');
	expect(journal).not.toContain('demo-admin');
});

it('при смене ключа сбрасывает согласие и сообщает, чего не хватает для возврата', async () => {
	key.mockResolvedValueOnce('id_ed25519').mockResolvedValueOnce('other_key');
	check
		.mockRejectedValueOnce('sudo_required')
		.mockRejectedValueOnce('sudo_required')
		.mockResolvedValueOnce({ ...report, return_issue: 'sudo_required' });
	render(Wizard, { oncancel });
	await enter();
	await fireEvent.click(screen.getByRole('radio', { name: 'SSH-ключ' }));
	await click('Проверить адрес');
	await click('Выбрать SSH-ключ');
	await screen.findByText('id_ed25519');
	await click(confirm);
	const consent = () => screen.findByRole('checkbox', { name: /Запомнить пароль sudo/ });
	await fireEvent.click(await consent());
	await fill('Пароль sudo', 'first');
	await click('Выбрать SSH-ключ');
	await screen.findByText('other_key');
	expect(screen.queryByLabelText('Пароль sudo')).toBeNull();
	expect(button(verify)).toBeEnabled();
	await click(verify);
	expect(await consent()).not.toBeChecked();
	await fill('Пароль sudo', 'second');
	await click('Проверить снова');
	expect(await screen.findByText(/Для возврата мастерской.*сохранить пароль sudo/)).toBeVisible();
	expect(commands.at(-1)?.[1]).not.toHaveProperty('rememberSudo');
});

it('если другой ключ отклонён, мастер не показывает прежний выбор и согласие для sudo', async () => {
	check.mockRejectedValueOnce('sudo_required');
	key.mockResolvedValueOnce('id_ed25519').mockRejectedValueOnce('key_public');
	render(Wizard, { oncancel });
	await enter();
	await fireEvent.click(screen.getByRole('radio', { name: 'SSH-ключ' }));
	await click('Проверить адрес');
	await click('Выбрать SSH-ключ');
	await screen.findByText('id_ed25519');
	await click(confirm);
	await fireEvent.click(await screen.findByRole('checkbox', { name: /Запомнить пароль sudo/ }));
	await fill('Пароль sudo', 'example');
	await click('Выбрать SSH-ключ');
	await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('.pub'));
	expect(screen.queryByText('id_ed25519')).toBeNull();
	expect(screen.queryByLabelText('Пароль sudo')).toBeNull();
	expect(button('Проверить снова')).toBeDisabled();
});

it('дополнительное согласие для создаваемого ключа сбрасывается при отказе от сохранения', async () => {
	render(Wizard, { oncancel });
	await enter();
	await click('Дополнительные настройки');
	const select = (name: RegExp) => screen.getByRole('checkbox', { name });
	await fireEvent.click(select(/Создать отдельный SSH-ключ/));
	await fireEvent.click(select(/Запомнить пароль sudo/));
	await fireEvent.click(select(/Запомнить доступ/));
	expect(screen.queryByRole('checkbox', { name: /Запомнить пароль sudo/ })).toBeNull();
	await fireEvent.click(select(/Запомнить доступ/));
	expect(select(/Создать отдельный SSH-ключ/)).not.toBeChecked();
	await click(verify);
	await click(confirm);
	await screen.findByText(report.system);
	expect(commands.at(-1)?.[1]).not.toHaveProperty('rememberSudo');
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
	expect(button('Установить рядом')).toBeDisabled();
	await fill('Логин владельца MyWork', 'owner');
	await fill('Пароль MyWork', 'test-workshop');
	await click('Установить рядом');
	await waitFor(() => expect(install).toHaveBeenCalledOnce());
	expect(commands.at(-1)).toEqual([
		'vps_install',
		{
			token: null,
			operationId,
			approval: { review_id, install_docker: false, https: null },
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
	expect(button('Установить рядом')).toBeDisabled();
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

it('Caddy и занятый 8443 оставляют SSH по умолчанию, выбор 18443 не меняет сервер до переноса', async () => {
	await toReport();
	expect(screen.getByText(/Caddy.*80.*443/)).toBeVisible();
	expect(screen.getByText(/8443.*занят.*18443/)).toBeVisible();
	expect(screen.getByText(/Только для меня по SSH/)).toBeVisible();
	expect(screen.getByRole('button', { name: 'Использовать 18443' })).toBeEnabled();
	await click('Использовать 18443');
	expect(screen.getByLabelText('Разрешённая сеть или IPv4')).toHaveValue('');
	expect(button(move)).toBeDisabled();
	await fill('Разрешённая сеть или IPv4', '203.0.113.9');
	expect(button(move)).toBeEnabled();
	expect(screen.getByText(/Сетевой экран Ubuntu выключен/)).toBeVisible();
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
	await click(move);
	await waitFor(() =>
		expect(commands.at(-1)).toEqual([
			'vps_install',
			{
				token,
				operationId,
				owner: null,
				approval: {
					review_id,
					install_docker: false,
					https: { ip: target.ip, bind: target.ip, source: '203.0.113.9/32', https_port: 18443 }
				}
			}
		])
	);
});
it('при установке пишет выбор адреса, причину блокировки и возврат к SSH до отправки', async () => {
	await toReport();
	await click('Использовать 18443');
	await fill('Разрешённая сеть или IPv4', '203.0.113.9/24');
	expect(button(move)).toBeDisabled();
	await fill('Разрешённая сеть или IPv4', '203.0.113.9');
	await click('Оставить только SSH');
	await click(move);
	await waitFor(() => expect(install).toHaveBeenCalledOnce());
	const rows = snapshot().entries.filter((e) => e.operation === report.support_id);
	const actions = rows.map((e) => e.message).join('\n');
	expect(actions).toContain('Открыта настройка HTTPS · 203.0.113.42:18443');
	expect(actions).toContain('Некорректная сеть · 203.0.113.9/24');
	expect(actions).toContain('Выбран адрес HTTPS · 203.0.113.42:18443 · сеть 203.0.113.9/32');
	expect(actions).toContain('Настройка HTTPS закрыта до отправки');
	expect(actions).toContain('Перенос на VPS · только SSH');
});

it('после нового адреса удаляет выбор порта и не применяет прежнее согласие', async () => {
	await toReport();
	await click('Использовать 18443');
	await click('Изменить подключение');
	await screen.findByText('Шаг 1 из 4');
	await fill('IP сервера', '203.0.113.9');
	install.mockResolvedValueOnce({
		operation_id: operationId,
		ip: '203.0.113.9',
		stage: 'paused',
		published: false,
		remembered: true
	});
	await click('Далее');
	await fill('Пароль SSH', 'test-next');
	check.mockResolvedValueOnce({
		...report,
		review_id: 'd'.repeat(32),
		inspection: { ...inspection, https_port: 18444 }
	});
	await click(verify);
	await click(confirm);
	expect(await screen.findByRole('button', { name: 'Использовать 18444' })).toBeEnabled();
	expect(screen.queryByRole('button', { name: 'Использовать 18443' })).toBeNull();
	await click(move);
	await waitFor(() =>
		expect(commands.at(-1)).toMatchObject([
			'vps_install',
			{ approval: { review_id: 'd'.repeat(32), https: null } }
		])
	);
});
it('за NAT требует выбора местного адреса, проверяет маску и запрашивает отдельное согласие для всех IPv4', async () => {
	check.mockResolvedValueOnce({
		...report,
		inspection: {
			...inspection,
			addresses: [inspection.addresses[0], { address: '192.168.9.4', network: '192.168.9.0/24' }]
		}
	});
	await toReport();
	await click('Использовать 18443');
	expect(button(move)).toBeDisabled();
	const select = screen.getByRole('combobox', { name: 'Местный адрес сервера' });
	Element.prototype.scrollIntoView ??= () => {};
	select.focus();
	const { default: user } = await import('@testing-library/user-event');
	await user.keyboard('{Enter}{Enter}');
	const label = 'Разрешённая сеть или IPv4';
	expect(screen.getByLabelText(label)).toHaveValue('192.168.10.0/24');
	await fill(label, '192.168.10.15/24');
	expect(button(move)).toBeDisabled();
	await fill(label, '0.0.0.0/0');
	expect(button(move)).toBeDisabled();
	await fireEvent.click(screen.getByRole('checkbox', { name: /Все IPv4/ }));
	expect(screen.getByText(/из интернета/)).toBeVisible();
	await click(move);
	await waitFor(() =>
		expect(commands.at(-1)).toMatchObject([
			'vps_install',
			{ approval: { https: { ip: target.ip, bind: '192.168.10.15', source: '0.0.0.0/0' } } }
		])
	);
});
it('Docker отсутствует и проверка пакетов прошла — установка только с согласия', async () => {
	check.mockResolvedValueOnce({
		...report,
		inspection: {
			...inspection,
			docker: 'missing',
			engine_version: null,
			compose_version: null,
			running: 0,
			stopped: 0
		}
	});
	await toReport();
	expect(button(move)).toBeDisabled();
	await click('Установить Docker и продолжить');
	expect(commands).toHaveLength(2);
	await click(move);
	await waitFor(() =>
		expect(commands.at(-1)).toMatchObject(['vps_install', { approval: { install_docker: true } }])
	);
});
it('нет HTTPS-портов — оставляет доступ через SSH', async () => {
	check.mockResolvedValueOnce({
		...report,
		inspection: { ...inspection, https_port: null },
		actions: ['install']
	});
	await toReport();
	expect(screen.getByText(/нет свободного порта HTTPS/i)).toBeVisible();
	expect(button(move)).toBeEnabled();
	expect(screen.queryByRole('button', { name: /Использовать 184/ })).toBeNull();
});
it.each([
	['docker', 'stopped', 'docker.service', /Docker остановлен/],
	['docker', 'unknown', 'docker', /состояние Docker/],
	['docker', 'incompatible', 'engine', /Docker.*28/],
	['docker', 'package_conflict', 'containerd', /конфликт.*containerd/i],
	['port', 'unavailable', 'http', /внутреннего HTTP/],
	['ownership', 'foreign', 'mywork.service', /mywork.service/],
	['disk', 'insufficient', '/var/lib/docker', /\/var\/lib\/docker.*2 КБ.*4 КБ/]
] as const)(
	'при %s/%s не предлагает установку и разрешает новую проверку',
	async (stage, code, resource, hint) => {
		check.mockResolvedValueOnce({
			...report,
			actions: [],
			review_id: null,
			problem: 'install_failed',
			issue: {
				stage,
				code,
				resource,
				source: 'server',
				expected: '4096',
				actual: '2048',
				checked_at: 1700000000
			}
		});
		render(Wizard, { oncancel });
		await enter();
		await click(verify);
		await click(confirm);
		expect(await screen.findByRole('alert')).toHaveTextContent(hint);
		expect(screen.queryByRole('button', { name: move })).toBeNull();
		await click('Проверить после исправления');
		await fill('Пароль SSH', 'test-ssh');
		await click(verify);
		expect(await screen.findByRole('button', { name: move })).toBeEnabled();
		expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check', 'vps_check']);
	}
);
it.each([
	{ inspection: null },
	{ inspection: { ...inspection, version: 2 } },
	{ review_id: null },
	{ actions: ['unsafe'] },
	{ actions: 'install' },
	{ inspection: { ...inspection, docker: 'stopped' } }
])('не разрешает установку без свежего осмотра %#', async (partial) => {
	check.mockResolvedValueOnce({ ...report, ...partial });
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await click(confirm);
	expect(await screen.findByRole('button', { name: 'Проверить после исправления' })).toBeVisible();
	expect(screen.queryByRole('button', { name: move })).toBeNull();
	expect(install).not.toHaveBeenCalled();
});
it('после входа по SSH объясняет отказ SFTP и открывает журнал этой проверки', async () => {
	check.mockRejectedValueOnce('sftp_unavailable');
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await click(confirm);
	expect(await screen.findByRole('alert')).toHaveTextContent(/SSH.*SFTP/);
	await click('Журнал этой попытки');
	const text = screen.getByLabelText('Содержимое файла') as HTMLTextAreaElement;
	expect(text.value).toContain((commands[1]![1] as { supportId: string }).supportId);
	expect(text.value).not.toMatch(/test-ssh|test-session/);
});
it('смена токена после выбора порта закрывает старое предложение', async () => {
	await toReport();
	await click('Использовать 18443');
	setToken('next', false, 2);
	await waitFor(() => expect(screen.queryByRole('button', { name: move })).toBeNull());
	expect(install).not.toHaveBeenCalled();
});

it('при неполной проверке пакетов не соглашается установить Docker', async () => {
	check.mockResolvedValueOnce({
		...report,
		inspection: { ...inspection, docker: 'missing', docker_setup: 'unknown' }
	});
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await click(confirm);
	expect(await screen.findByRole('button', { name: 'Проверить после исправления' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Установить Docker и продолжить' })).toBeNull();
});

it('после sudo и остановленного Docker запрашивает очищенные пароли перед повторной проверкой', async () => {
	probe.mockResolvedValue({ ...proof, known: true });
	check.mockRejectedValueOnce('sudo_required').mockResolvedValueOnce({
		...report,
		actions: [],
		review_id: null,
		problem: 'install_failed',
		inspection: { ...inspection, docker: 'stopped' },
		issue: {
			source: 'server',
			stage: 'docker',
			code: 'stopped',
			resource: 'docker.service',
			expected: 'active',
			actual: 'inactive',
			checked_at: 1700000000
		}
	});
	render(Wizard, { oncancel });
	await enter();
	await click(verify);
	await screen.findByLabelText('Пароль sudo');
	await fill('Пароль sudo', 'test-sudo');
	await click('Проверить снова');
	await click('Проверить после исправления');
	expect(screen.getByLabelText('Пароль SSH')).toHaveValue('');
	expect(screen.getByLabelText('Пароль sudo')).toHaveValue('');
	await fill('Пароль sudo', 'next-sudo');
	expect(button(verify)).toBeDisabled();
	await fill('Пароль SSH', 'next-ssh');
	await click(verify);
	expect(await screen.findByRole('button', { name: move })).toBeEnabled();
	expect(commands.at(-1)).toMatchObject([
		'vps_check',
		{ credential: { method: 'password', password: 'next-ssh' }, sudoPassword: 'next-sudo' }
	]);
	expect(install).not.toHaveBeenCalled();
});
