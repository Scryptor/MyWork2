import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import Server from './Server.svelte';
import { trackQueue } from '#lib/app/session-reset.js';
import { resetSupport, supportReport } from '#lib/support/journal.js';

const operationId = 'synthetic-id';
const review_id = 'b'.repeat(32);
const support_id = 'd'.repeat(32);
const ip = '203.0.113.44';
const endpoint = { ip, bind: ip, source: '203.0.113.0/24', https_port: 18452 };
const inspection = {
	version: 1,
	docker: 'compatible',
	docker_setup: null,
	http_port: 8080,
	https_port: 18452,
	services: [
		{ port: 443, name: 'caddy' },
		{ port: 8443, name: null }
	],
	addresses: [{ address: ip, network: endpoint.source }],
	services_status: 'checked',
	addresses_known: true,
	checked_at: 1700000000,
	proxy: 'none',
	running: 2,
	stopped: 0,
	ufw: 'active',
	engine_version: '28.6.1',
	compose_version: '2.40.2'
};
const https = {
	proxy: 'container',
	status: 'confirmed',
	rule: 'owned',
	local: 'ok',
	rollback: 'none',
	rollback_issue: null,
	archive_issue: null,
	issue: null,
	backup_ready: true,
	deadline: null,
	publication_id: 'a'.repeat(32),
	ca_sha256: 'e'.repeat(64),
	revision: 'a'.repeat(64),
	...endpoint
};
const status = {
	inspection,
	route: 'ssh',
	ssh_checked: true,
	workstation: 'unchecked',
	actions: ['diagnose', 'publish'],
	review_id,
	support_id,
	https: {
		...https,
		proxy: 'none',
		status: 'off',
		rule: 'unknown',
		local: 'unchecked',
		ip: null,
		bind: null,
		source: null,
		https_port: null,
		publication_id: null,
		ca_sha256: null
	},
	operation_id: operationId,
	ip: '203.0.113.44',
	stage: 'ready' as const,
	remembered: true,
	published: false,
	version: '0.0.1',
	free_bytes: 4096
};
it('предлагает только отмену после создания местной мастерской', async () => {
	render(Server, {
		status: { ...status, stage: 'paused', problem: 'setup_superseded', can_cancel: true },
		oncancel
	});
	expect(screen.getByText(/до создания мастерской на компьютере/)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Продолжить установку' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Войти по SSH' })).toBeNull();
	expect(screen.getByRole('button', { name: 'Отменить установку' })).toBeEnabled();
});

const shared = {
	...status,
	inspection: { ...inspection, proxy: 'container' },
	https,
	workstation: 'ok',
	route: 'https',
	actions: ['diagnose', 'open_ssh', 'renew'],
	published: true,
	invitation: 'MW1.test',
	address: '203.0.113.44:18452',
	code: 'ABCD'
};
const token = 'test-session';
const commands: [string, unknown][] = [];
const respond = vi.fn();
const oncancel = vi.fn();
beforeEach(() => {
	resetSupport();
	vi.resetAllMocks();
	commands.length = 0;
	setToken(token, false, 1);
	mockIPC((name, args) => {
		commands.push([name, args]);
		return respond();
	});
});
afterEach(() => {
	clearToken();
	leaveDesktop();
	vi.useRealTimers();
});
const click = async (name: string) => fireEvent.click(await screen.findByRole('button', { name }));

it('копирует только приглашение, по отдельному запросу сохраняет сертификат, не меняет доверие ОС', async () => {
	const writeText = vi.fn().mockResolvedValue(undefined);
	const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
	Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
	try {
		respond.mockResolvedValueOnce(shared).mockResolvedValueOnce(true);
		render(Server, { status: shared, oncancel });
		await click('Скопировать приглашение');
		await waitFor(() => expect(writeText).toHaveBeenCalledWith(shared.invitation));
		expect(commands).toEqual([['vps_status', { token }]]);
		expect(screen.queryByRole('button', { name: 'Сохранить сертификат' })).toBeNull();
		await click('Вход через браузер');
		await click('Сохранить сертификат');
		expect(await screen.findByText(/Связка ключей/)).toBeVisible();
		expect(commands).toEqual([
			['vps_status', { token }],
			['vps_export_certificate', { token, operationId }]
		]);
		expect(screen.getByText(/Windows/)).toBeVisible();
		expect(screen.getByText(/Linux/)).toBeVisible();
	} finally {
		if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard);
		else Reflect.deleteProperty(navigator, 'clipboard');
	}
});

it.each(['expired', 'another', 'denied', 'offline'] as const)(
	'перед копированием отклоняет старое приглашение при %s',
	async (reason) => {
		const writeText = vi.fn();
		const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
		Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
		try {
			if (reason === 'expired')
				respond.mockResolvedValueOnce({
					...shared,
					published: false,
					invitation: null,
					workstation: 'unchecked'
				});
			else if (reason === 'another')
				respond.mockResolvedValueOnce({ ...shared, operation_id: 'other' });
			else respond.mockRejectedValueOnce(reason === 'denied' ? 'denied' : 'retry');
			render(Server, { status: shared, oncancel });
			await click('Скопировать приглашение');
			await waitFor(() => expect(find('Скопировать приглашение')).toBeNull());
			expect(commands).toEqual([['vps_status', { token }]]);
			expect(writeText).not.toHaveBeenCalled();
			expect(screen.queryByDisplayValue(shared.invitation)).toBeNull();
		} finally {
			if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard);
			else Reflect.deleteProperty(navigator, 'clipboard');
		}
	}
);

it('по истечении срока сертификата убирает приглашение без сетевого опроса', async () => {
	vi.useFakeTimers();
	const current = { ...shared, certificate_expires: Math.floor(Date.now() / 1000) + 2 };
	render(Server, { status: current, oncancel });
	expect(find('Скопировать приглашение')).toBeVisible();
	await vi.advanceTimersByTimeAsync(2500);
	expect(find('Скопировать приглашение')).toBeNull();
	expect(commands).toEqual([]);
});

it('сбой SSH не запускает установку и не блокирует работу', async () => {
	respond.mockRejectedValueOnce('ssh_unreachable').mockResolvedValueOnce(status);
	render(Server, { status, oncancel });
	await click('Проверить сервер');
	expect(await screen.findByRole('alert')).toHaveTextContent('SSH');
	await click('Проверить сервер');
	await waitFor(() =>
		expect(commands).toEqual(
			Array(2).fill([
				'vps_recheck',
				{ supportId: expect.stringMatching(/^[a-f0-9]{32}$/), token, operationId }
			])
		)
	);
	expect(screen.queryByRole('alert')).toBeNull();
});

it('не позволяет забыть единственный вход по SSH, при доступе по IP просит подтверждение', async () => {
	const { rerender } = render(Server, { status, oncancel });
	const forget = 'Забыть доступ к VPS';
	expect(screen.queryByRole('button', { name: forget })).toBeNull();
	await rerender({ status: shared, oncancel });
	await click('Управление сервером');
	await click(forget);
	expect(await screen.findByRole('alertdialog')).toHaveTextContent(/по IP/);
	expect(screen.getByRole('alertdialog')).toHaveTextContent(
		/отдельный ключ MyWork.*~\/\.ssh\/authorized_keys/
	);
	await click('Отмена');
	expect(commands).toEqual([]);
});

it('показывает время последней успешной копии на VPS, не выдаёт сбой за успех', async () => {
	respond
		.mockRejectedValueOnce('backup_failed')
		.mockResolvedValueOnce({ ...status, backup_at: '2026-03-01T12:33:00' });
	render(Server, { status, oncancel });
	expect(screen.getByText('Успешных копий пока нет')).toBeVisible();
	expect(screen.getByText(/03:00/)).toHaveTextContent(/папки заказов/);
	await click('Создать копию на VPS');
	expect(await screen.findByRole('alert')).toHaveTextContent(/копи/);
	await click('Создать копию на VPS');
	expect(await screen.findByText('1 марта 2026, 12:33')).toBeVisible();
	expect(commands).toEqual(
		Array(2).fill([
			'vps_backup',
			{ supportId: expect.stringMatching(/^[a-f0-9]{32}$/), token, operationId }
		])
	);
});

it('для команды продолжения сохраняет токен и показывает только проверенный итог', async () => {
	respond
		.mockResolvedValueOnce({ ...status, problem: 'publish_failed' })
		.mockResolvedValueOnce(null);
	render(Server, { status: { ...status, stage: 'paused' }, oncancel, connecting: true });
	await click('Продолжить установку');
	expect(await screen.findByRole('alert')).toHaveTextContent('HTTPS');
	await click('Открыть мастерскую');
	await waitFor(() =>
		expect(commands).toEqual([
			['vps_resume', { token, operationId }],
			['vps_connect', { token, operationId }]
		])
	);
});

it('при успешном результате сам открывает мастерскую, не повторяет вход', async () => {
	vi.useFakeTimers();
	respond.mockResolvedValue(null);
	render(Server, { status: shared, oncancel, connecting: true });
	await vi.advanceTimersByTimeAsync(2200);
	await vi.advanceTimersByTimeAsync(5000);
	expect(commands).toEqual([['vps_connect', { token, operationId }]]);
});

it('не раскрывает данные прежнего профиля при потере прав', async () => {
	respond.mockRejectedValueOnce('denied');
	render(Server, { status: shared, oncancel });
	await click('Проверить сервер');
	expect(await screen.findByRole('alert')).toHaveTextContent(/прав/);
	expect(screen.queryByText(shared.address)).toBeNull();
	expect(screen.queryByRole('button', { name: 'Скопировать приглашение' })).toBeNull();
});

it('продолжает опрос после потери связи и показывает подтверждённый результат операции', async () => {
	vi.useFakeTimers();
	respond.mockRejectedValueOnce('retry').mockResolvedValueOnce({ ...status, stage: 'paused' });
	render(Server, {
		status: { ...status, stage: 'transferring', sent_bytes: 300, total_bytes: 900 },
		connecting: true,
		oncancel
	});
	expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '300');
	await vi.advanceTimersByTimeAsync(1100);
	expect(screen.getByRole('alert')).toHaveTextContent(/ответ/);
	await vi.advanceTimersByTimeAsync(4000);
	expect(screen.getByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
	expect(commands).toEqual(Array(2).fill(['vps_status', { token }]));
});

it('восстанавливает вход по SSH для прежнего профиля без повторной установки или переноса', async () => {
	const profile = { ...shared, remembered: false };
	respond
		.mockResolvedValueOnce({
			operation_id: 'recheck',
			known: true,
			fingerprint: 'SHA256:synthetic'
		})
		.mockResolvedValueOnce({ status: shared });
	render(Server, { status: profile, oncancel });
	await click('Войти по SSH');
	expect(screen.getByLabelText('IP сервера')).toHaveValue(profile.ip);
	expect(screen.getByLabelText('IP сервера')).toHaveAttribute('readonly');
	await fireEvent.input(screen.getByLabelText('Логин SSH'), { target: { value: 'operator' } });
	await fireEvent.input(screen.getByLabelText('Пароль SSH'), { target: { value: 'synthetic' } });
	await click('Проверить подключение SSH');
	expect(await screen.findByRole('button', { name: 'Изменить подключение SSH' })).toBeVisible();
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
	expect(commands[0]?.[1]).toMatchObject({
		token,
		profileId: operationId,
		target: { ip: profile.ip, login: 'operator', port: 22 }
	});
});

it('скачивает и проверяет только имеющуюся копию без передачи пути в окно', async () => {
	const withCopy = { ...status, backup_at: '2026-03-01T12:33:00' };
	respond.mockResolvedValueOnce(withCopy).mockResolvedValueOnce(true);
	const { rerender } = render(Server, { status, oncancel });
	expect(screen.queryByRole('button', { name: 'Проверить восстановление' })).toBeNull();
	await rerender({ status: withCopy, oncancel });
	await click('Проверить восстановление');
	expect(await screen.findByText(/Копия проверена/)).toBeVisible();
	await click('Скачать на этот компьютер');
	expect(await screen.findByText(/Копия сохранена/)).toBeVisible();
	expect(commands).toEqual([
		[
			'vps_verify_backup',
			{ supportId: expect.stringMatching(/^[a-f0-9]{32}$/), token, operationId }
		],
		['vps_download_backup', { token, operationId }]
	]);
});

it('обновление сервера требует согласия и проверяет версию из ответа', async () => {
	const update = { ...status, update_version: '0.0.2' };
	respond.mockResolvedValueOnce(update);
	render(Server, { status: update, oncancel });
	await click('Обновить сервер');
	const dialog = await screen.findByRole('alertdialog');
	expect(dialog).toHaveTextContent('0.0.2');
	expect(dialog).toHaveTextContent(/копи/);
	expect(commands).toEqual([]);
	await click('Обновить и перезапустить');
	expect(await screen.findByRole('alert')).toHaveTextContent(/версии/);
	expect(commands).toEqual([
		['vps_upgrade', { supportId: expect.stringMatching(/^[a-f0-9]{32}$/), token, operationId }]
	]);
});

it('для возврата с VPS объясняет остановку и перенос в новую папку, ждёт подтверждения', async () => {
	respond.mockResolvedValue(undefined);
	render(Server, { status: shared, oncancel });
	await click('Управление сервером');
	await click('Вернуться на этот компьютер');
	const dialog = await screen.findByRole('alertdialog');
	expect(dialog).toHaveTextContent(/всех сотрудников/);
	expect(dialog).toHaveTextContent(/новую папку/);
	expect(dialog).toHaveTextContent(/До остановки.*SSH.*sudo.*SFTP/);
	expect(commands).toEqual([]);
	await click('Остановить и перенести');
	await waitFor(() =>
		expect(commands).toEqual([
			[
				'vps_return_local',
				{ token, operationId, supportId: expect.stringMatching(/^[a-f0-9]{32}$/) }
			]
		])
	);
});

it('разделяет неудачные возвраты одной мастерской по номеру попытки', async () => {
	respond
		.mockRejectedValueOnce('return_access:sudo_required')
		.mockRejectedValueOnce('return_access:sftp_unavailable');
	render(Server, { status: shared, oncancel });
	await click('Управление сервером');
	for (let n = 1; n <= 2; n++) {
		await click('Вернуться на этот компьютер');
		await click('Остановить и перенести');
		expect(await screen.findByRole('alert')).toHaveTextContent(/не останавливал сервер/);
		expect(commands).toHaveLength(n);
	}
	const [first, second] = commands.map(([, args]) => (args as { supportId: string }).supportId);
	expect(first).toMatch(/^[a-f0-9]{32}$/);
	expect(second).toMatch(/^[a-f0-9]{32}$/);
	expect(first).not.toBe(second);
	const { text } = supportReport('vps', 'failure', undefined, undefined, undefined, undefined, {
		operation: second!
	});
	expect(text).toContain('sftp_unavailable');
	expect(text).not.toContain('sudo_required');
});

it.each(['sudo_required', 'key_locked', 'sftp_unavailable', 'store_locked'])(
	'при отказе до остановки (%s) направляет к настройке SSH',
	async (reason) => {
		respond.mockRejectedValueOnce('return_access:' + reason);
		const onreturn = vi.fn();
		render(Server, { status: shared, oncancel, onreturn });
		await click('Управление сервером');
		await click('Вернуться на этот компьютер');
		await click('Остановить и перенести');
		const alert = await screen.findByRole('alert');
		expect(alert).toHaveTextContent(/MyWork не останавливал сервер/);
		expect(alert).toHaveTextContent(/Изменить подключение SSH/);
		if (reason === 'sudo_required') expect(alert).toHaveTextContent(/Запомнить пароль sudo/);
		expect(onreturn).not.toHaveBeenCalled();
		expect(commands).toHaveLength(1);
		expect(find('Изменить подключение SSH')).toBeEnabled();
	}
);

it('после потери связи в процессе возврата не обещает, что сервер остался включён', async () => {
	respond.mockRejectedValueOnce('retry');
	render(Server, { status: shared, oncancel });
	await click('Управление сервером');
	await click('Вернуться на этот компьютер');
	await click('Остановить и перенести');
	expect(await screen.findByRole('alert')).not.toHaveTextContent(/не останавливал сервер/);
});

it('при подключении после переноса ещё не предлагает обратный перенос', () => {
	render(Server, { status: shared, oncancel, connecting: true });
	expect(screen.queryByRole('button', { name: 'Вернуться на этот компьютер' })).toBeNull();
});

it('при ошибке записи настроек предлагает проверить доступ к папке данных', () => {
	render(Server, {
		status: { ...status, stage: 'paused', problem: 'save_failed' },
		oncancel,
		connecting: true
	});
	expect(screen.getByRole('alert')).toHaveTextContent('Проверьте доступ к папке данных');
	expect(screen.getByRole('alert')).not.toHaveTextContent('Недостаточно места');
});

it('приостановка скрывает необработанный текст SSH и не отправляет команды автоматически', async () => {
	vi.useFakeTimers();
	render(Server, {
		status: { ...status, stage: 'paused', problem: 'internal output /tmp/test' },
		oncancel,
		connecting: true
	});
	await vi.advanceTimersByTimeAsync(60_000);
	expect(screen.getByRole('alert')).toHaveTextContent('Проверьте подключение к VPS');
	expect(screen.getByRole('alert')).not.toHaveTextContent('/tmp/test');
	expect(screen.queryByRole('button', { name: 'Продолжить установку' })).toBeNull();
	expect(commands).toEqual([]);
});

it('пустой ответ о состоянии прерывает опрос до ручной проверки, повторно установку не запускает', async () => {
	vi.useFakeTimers();
	respond.mockResolvedValueOnce(null).mockResolvedValueOnce({ ...status, stage: 'paused' });
	render(Server, { status: { ...status, stage: 'checking' }, connecting: true, oncancel });
	await vi.advanceTimersByTimeAsync(60_000);
	expect(commands).toEqual([['vps_status', { token }]]);
	expect(screen.getByRole('alert')).toHaveTextContent(/состояние установки/);
	expect(screen.getByRole('button', { name: 'Закрыть мастер' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Продолжить установку' })).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Проверить состояние' }));
	await vi.advanceTimersByTimeAsync(1000);
	expect(screen.getByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
	expect(commands).toEqual(Array(2).fill(['vps_status', { token }]));
});

async function enterSsh() {
	expect(screen.getByLabelText('IP сервера')).toHaveValue(status.ip);
	expect(screen.getByLabelText('IP сервера')).toHaveAttribute('readonly');
	await fireEvent.input(screen.getByLabelText('Логин SSH'), { target: { value: 'operator' } });
	await fireEvent.input(screen.getByLabelText('Пароль SSH'), { target: { value: 'synthetic' } });
}

it.each([
	{ problem: 'needs_connection', firstRun: true },
	{ problem: 'store_locked', firstRun: false },
	{ problem: 'ssh_unreachable', firstRun: false }
])(
	'после $problem повторяет вход по SSH и ждёт подтверждения для прежней операции',
	async ({ problem, firstRun }) => {
		const paused = { ...status, stage: 'paused' as const };
		respond
			.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
			.mockResolvedValueOnce({ status: paused })
			.mockResolvedValueOnce({ ...status, stage: 'checking' });
		render(Server, { status: { ...paused, problem }, firstRun, connecting: true, oncancel });
		await click('Войти по SSH');
		await enterSsh();
		await click('Проверить подключение SSH');
		expect(await screen.findByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
		expect(screen.queryByRole('alert')).toBeNull();
		const auth = firstRun ? null : token;
		expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
		expect(commands[0]?.[1]).toMatchObject({
			token: auth,
			profileId: operationId,
			transfer: !firstRun
		});
		expect(commands[1]?.[1]).toMatchObject({ token: auth, operationId });
		await click('Продолжить установку');
		await waitFor(() =>
			expect(commands.at(-1)).toEqual(['vps_resume', { token: auth, operationId }])
		);
	}
);

it('при отказе возобновления переходит к повторной проверке доступа', async () => {
	respond.mockRejectedValueOnce('host_changed');
	render(Server, { status: { ...status, stage: 'paused' }, connecting: true, oncancel });
	await click('Продолжить установку');
	expect(await screen.findByRole('alert')).toHaveTextContent('Ключ сервера изменился');
	expect(screen.queryByRole('button', { name: 'Продолжить установку' })).toBeNull();
	expect(screen.getByRole('button', { name: 'Войти по SSH' })).toBeEnabled();
	expect(commands).toEqual([['vps_resume', { token, operationId }]]);
});

it('при первой установке без администратора заново проверяет тот же VPS и запрашивает владельца', async () => {
	respond
		.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
		.mockResolvedValueOnce({
			system: 'Ubuntu 24.04',
			free_bytes: 4096,
			remembered: true,
			inspection,
			actions: ['install'],
			review_id,
			support_id
		});
	render(Server, {
		status: { ...status, stage: 'paused', problem: 'missing_admin' },
		connecting: true,
		firstRun: true,
		oncancel
	});
	await click('Ввести данные владельца');
	await enterSsh();
	await click('Проверить сервер');
	expect(await screen.findByLabelText('Логин владельца MyWork')).toBeVisible();
	expect(screen.getByRole('button', { name: 'Установить рядом' })).toBeDisabled();
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
	expect(commands[0]?.[1]).toMatchObject({
		token: null,
		target: { ip: status.ip },
		transfer: false
	});
	expect(commands[0]?.[1]).not.toHaveProperty('profileId');
});

const issue = {
	source: 'workstation',
	stage: 'tcp',
	code: 'timeout',
	resource: shared.address,
	expected: null,
	actual: null,
	checked_at: 1700000000
};
const pending = {
	...status,
	inspection: shared.inspection,
	https: { ...https, status: 'pending', rule: 'available' },
	workstation: 'failed',
	issue,
	problem: 'publish_failed',
	actions: ['diagnose', 'cancel', 'allow']
};
const actionArgs = { token, operationId, supportId: expect.stringMatching(/^[a-f0-9]{32}$/) };
const find = (name: string) => screen.queryByRole('button', { name });
const enterNetwork = () =>
	fireEvent.input(screen.getByLabelText('Разрешённая сеть или IPv4'), {
		target: { value: endpoint.source }
	});
it('пишет причину блокировки и отмену HTTPS до отправки на VPS', async () => {
	render(Server, { status, oncancel });
	await click('Использовать 18452');
	const network = screen.getByRole('textbox', { name: /Разрешённая сеть/ });
	await fireEvent.input(network, { target: { value: '203.0.113.3/24' } });
	expect(find('Настроить HTTPS')).toBeDisabled();
	await fireEvent.input(network, { target: { value: endpoint.source } });
	await click('Настроить HTTPS');
	await click('Отмена');
	const { text } = supportReport('vps');
	expect(text).toContain('Открыта настройка HTTPS');
	expect(text).toContain('Некорректная сеть · 203.0.113.3/24');
	expect(text).toContain('Подтверждение отменено · publish');
	expect(text).not.toContain('Отправлена команда HTTPS');
	expect(commands).toEqual([]);
});
it('при занятом порте HTTPS отдельно подтверждает адрес и одно правило UFW после проверки TCP', async () => {
	respond.mockResolvedValueOnce(pending).mockResolvedValueOnce(shared);
	render(Server, { status, oncancel });
	await click('Использовать 18452');
	await enterNetwork();
	await click('Настроить HTTPS');
	const dialog = await screen.findByRole('alertdialog');
	expect(dialog).toHaveTextContent(endpoint.source);
	expect(dialog).toHaveTextContent(shared.address);
	expect(commands).toEqual([]);
	await click('Включить и проверить');
	expect(await screen.findByRole('alert')).toHaveTextContent(
		/этого компьютера.*время.*сертификат/i
	);
	const sent = (commands[0]![1] as { supportId: string }).supportId;
	const messages = supportReport('vps')
		.selected.filter((e) => e.operation === sent)
		.map((e) => e.message)
		.join('\n');
	expect(messages).toContain('Открыта настройка HTTPS');
	expect(messages).toContain(endpoint.source);
	expect(messages).toContain('Отправлена команда HTTPS · publish');
	expect(messages).not.toContain('Подтверждение отменено');
	expect(screen.getByText(/На сервере.*HTTPS.*18452/)).toBeVisible();
	expect(find('Скопировать приглашение')).toBeNull();
	await click('Разрешить в UFW');
	const rule = await screen.findByRole('alertdialog');
	expect(rule).toHaveTextContent(/203\.0\.113\.0\/24.*TCP.*203\.0\.113\.44.*18452/);
	expect(rule).toHaveTextContent(/одно входящее правило.*сетев.*экран.*Ubuntu/i);
	expect(rule.textContent?.match(/203\.0\.113\.44:18452/g)).toHaveLength(1);
	expect(rule).not.toHaveTextContent(/Адрес для коллег/);
	expect(commands).toEqual([
		['vps_https', { ...actionArgs, action: { kind: 'publish', review_id, endpoint } }]
	]);
	await click('Добавить правило и проверить');
	expect(await screen.findByRole('button', { name: 'Скопировать приглашение' })).toBeEnabled();
	expect(commands[1]).toEqual([
		'vps_https',
		{ ...actionArgs, action: { kind: 'allow', review_id, endpoint } }
	]);
	expect((commands[1]![1] as { supportId: string }).supportId).not.toEqual(
		(commands[0]![1] as { supportId: string }).supportId
	);
});
it.each([
	['tcp', 'refused', /отклонено.*сертификат/i],
	['tls', 'verify', /сертификат/i],
	['http', 'status', /HTTP 503/],
	['identity', 'mismatch', /мастерск.*не совпад/i],
	['certificate', 'expired', /срок.*сертификат/i],
	['certificate', 'authority', /центр.*сертификац/i],
	['certificate', 'csr', /запрос.*сертификат/i],
	['certificate', 'signature', /подпи[сш]/i],
	['certificate', 'ip', /IP/],
	['proxy_image', 'pull', /загрузить.*образ/i],
	['proxy_image', 'platform', /образ.*linux\/amd64/i],
	['proxy', 'start', /запустить.*HTTPS/i],
	['https_local', 'verify', /проверить HTTPS на сервере/i],
	['approval', 'expired', /время.*подтвержден/i]
] as const)('при %s/%s объясняет этап и не выдаёт приглашение', async (stage, code, hint) => {
	render(Server, {
		status: {
			...shared,
			published: false,
			issue: { ...issue, stage, code, actual: '503' },
			problem: 'publish_failed',
			actions: ['diagnose'],
			workstation: 'failed'
		},
		oncancel
	});
	expect(screen.getByRole('alert')).toHaveTextContent(hint);
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Разрешить в UFW')).toBeNull();
});
it.each(['unknown', 'inactive', 'conflict'])(
	'при UFW %s тайм-аут не разрешает добавление правила',
	(ufw) => {
		render(Server, {
			status: { ...pending, inspection: { ...pending.inspection, ufw } },
			oncancel
		});
		expect(find('Разрешить в UFW')).toBeNull();
	}
);
it('после потери ответа не повторяет изменение и требует новой диагностики', async () => {
	respond.mockRejectedValueOnce('retry').mockResolvedValueOnce(status);
	render(Server, { status: pending, oncancel });
	await click('Оставить только SSH');
	expect(await screen.findByRole('alertdialog')).toHaveTextContent(/HTTPS/);
	await click('Отменить настройку');
	await waitFor(() => expect(find('Уточнить состояние')).toBeEnabled());
	expect(find('Оставить только SSH')).toBeNull();
	expect(find('Разрешить в UFW')).toBeNull();
	expect(commands).toEqual([
		['vps_https', { ...actionArgs, action: { kind: 'cancel', review_id, endpoint } }]
	]);
	await click('Уточнить состояние');
	await waitFor(() => expect(find('Использовать 18452')).toBeEnabled());
	expect(commands[1]).toEqual(['vps_https', { ...actionArgs, action: { kind: 'diagnose' } }]);
});
it('при чужом ресурсе не предлагает перезапуск, повторный перенос и публикацию', async () => {
	render(Server, {
		status: {
			...status,
			problem: 'occupied',
			issue: { ...issue, stage: 'ownership', code: 'foreign', resource: 'mywork.service' }
		},
		oncancel
	});
	expect(screen.getByRole('alert')).toHaveTextContent('mywork.service');
	expect(find('Использовать 18452')).toBeNull();
	if (find('Управление сервером')) await click('Управление сервером');
	expect(find('Перезапустить сервер')).toBeNull();
	expect(find('Вернуться на этот компьютер')).toBeNull();
	expect(find('Проверить ещё раз')).toBeEnabled();
});
it('старый ответ позволяет запросить диагноз, но не даёт запускать службы', async () => {
	const old = {
		operation_id: operationId,
		stage: 'ready' as const,
		ip,
		remembered: false,
		published: false
	};
	respond.mockResolvedValueOnce(status);
	render(Server, { status: old, oncancel });
	expect(find('Включить доступ коллег')).toBeNull();
	expect(find('Перезапустить сервер')).toBeNull();
	await click('Проверить ещё раз');
	expect(await screen.findByRole('button', { name: 'Использовать 18452' })).toBeEnabled();
	expect(commands).toEqual([['vps_https', { ...actionArgs, action: { kind: 'diagnose' } }]]);
});
it('после смены сеанса или отказа в праве не возвращает приглашение после запоздалой проверки', async () => {
	const late = Promise.withResolvers<typeof shared>();
	respond.mockReturnValueOnce(late.promise);
	render(Server, { status: pending, oncancel });
	await click('Проверить ещё раз');
	setToken('next', false, 2);
	late.resolve(shared);
	await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/прав/));
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Разрешить в UFW')).toBeNull();
	expect(screen.queryByText(ip)).toBeNull();
});
it('смена профиля закрывает подтверждение и отменяет старую команду', async () => {
	const { rerender } = render(Server, { status: pending, oncancel });
	await click('Разрешить в UFW');
	await screen.findByRole('alertdialog');
	await rerender({ status: { ...status, operation_id: 'different', ip: '192.0.2.1' }, oncancel });
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(commands).toEqual([]);
});
it('при замене системного nginx предупреждает о сроке, подтверждает только новый проверенный маршрут', async () => {
	const deadline = Math.floor(Date.now() / 1000) + 300;
	const migrating = {
		...shared,
		published: false,
		actions: ['diagnose', 'confirm', 'cancel'],
		https: { ...https, deadline, status: 'pending' }
	};
	respond.mockResolvedValueOnce(migrating).mockResolvedValueOnce(shared);
	render(Server, {
		status: {
			...shared,
			actions: ['diagnose', 'migrate', 'open_ssh'],
			inspection: { ...inspection, proxy: 'legacy' },
			https: { ...https, proxy: 'legacy' }
		},
		oncancel
	});
	await click('Перейти на отдельный nginx');
	await enterNetwork();
	await click('Настроить HTTPS');
	expect(await screen.findByRole('alertdialog')).toHaveTextContent(/перерыв.*5 минут/i);
	await click('Переключить и проверить');
	expect(await screen.findByRole('button', { name: 'Подтвердить переход' })).toBeEnabled();
	expect(find('Оставить только SSH')).toBeNull();
	expect(find('Скопировать приглашение')).toBeNull();
	await click('Подтвердить переход');
	await click('Завершить переход');
	await waitFor(() => expect(find('Скопировать приглашение')).toBeVisible());
	expect(commands).toEqual(
		['migrate', 'confirm'].map((kind) => [
			'vps_https',
			{ ...actionArgs, action: { kind, review_id, endpoint } }
		])
	);
});
it.each([true, false])(
	'перед переходом на SSH предупреждает о перезапуске и повторном входе, сохранение SSH %s',
	async (remembered) => {
		respond.mockResolvedValueOnce({ ...status, remembered }).mockResolvedValueOnce(undefined);
		render(Server, { status: { ...shared, remembered }, oncancel });
		await click('Открыть через SSH');
		const dialog = await screen.findByRole('alertdialog');
		expect(dialog).toHaveTextContent(/перезапустится/i);
		expect(dialog).toHaveTextContent(/снова войти в MyWork/i);
		if (!remembered) expect(dialog).toHaveTextContent(/заново войти по SSH/i);
		expect(commands).toEqual([]);
		await click('Переключить этот компьютер');
		await waitFor(() =>
			expect(commands).toEqual([
				['vps_https', { ...actionArgs, action: { kind: 'open_ssh', review_id } }],
				['vps_connect', { token, operationId }]
			])
		);
		expect(screen.queryByText(/Можно работать с мастерской/)).toBeNull();
		expect(await screen.findByText(/перезапуск.*SSH/i)).toBeVisible();
	}
);

it('при несохранённых изменениях не меняет маршрут и не перезапускает программу', async () => {
	const release = trackQueue({ unsaved: () => true, flush: async () => false, discard: vi.fn() });
	try {
		render(Server, { status: shared, oncancel });
		await click('Открыть через SSH');
		await click('Переключить этот компьютер');
		expect(await screen.findByRole('alert')).toHaveTextContent(/сохранить все изменения/);
		expect(commands).toEqual([]);
	} finally {
		release();
	}
});

it('если перезапуск прервался, повторяет открытие без повторной смены маршрута', async () => {
	respond
		.mockResolvedValueOnce(status)
		.mockRejectedValueOnce('ssh_unreachable')
		.mockResolvedValueOnce(undefined);
	render(Server, { status: shared, oncancel });
	await click('Открыть через SSH');
	await click('Переключить этот компьютер');
	expect(await screen.findByRole('alert')).toHaveTextContent(/SSH/);
	expect(screen.queryByText(/Можно работать с мастерской/)).toBeNull();
	await click('Открыть мастерскую');
	await waitFor(() =>
		expect(commands.map(([name]) => name)).toEqual(['vps_https', 'vps_connect', 'vps_connect'])
	);
});

it('после нового входа предлагает завершить переход на SSH и снова проверяет очередь и права', async () => {
	const saved = {
		...status,
		remembered: false,
		ssh_checked: false,
		ssh_restart_required: true,
		actions: ['diagnose'],
		review_id: null
	};
	render(Server, { status: saved, oncancel });
	expect(screen.getByText(/Выбран SSH/)).toBeVisible();
	expect(find('Открыть через SSH')).toBeNull();
	const release = trackQueue({ unsaved: () => true, flush: async () => false, discard: vi.fn() });
	try {
		await click('Открыть мастерскую');
		expect(await screen.findByRole('alert')).toHaveTextContent(/сохранить все изменения/);
		expect(commands).toEqual([]);
	} finally {
		release();
	}
	respond.mockRejectedValueOnce('denied');
	await click('Открыть мастерскую');
	await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/прав/));
	expect(find('Открыть мастерскую')).toBeNull();
	expect(commands).toEqual([['vps_connect', { token, operationId }]]);
});

it('при потере ответа о смене маршрута проверка возвращает предложение перезапуска', async () => {
	respond
		.mockRejectedValueOnce('retry')
		.mockResolvedValueOnce({ ...status, ssh_restart_required: true })
		.mockResolvedValueOnce(undefined);
	render(Server, { status: shared, oncancel });
	await click('Открыть через SSH');
	await click('Переключить этот компьютер');
	await waitFor(() => expect(find('Уточнить состояние')).toBeEnabled());
	await click('Уточнить состояние');
	expect(await screen.findByText(/Выбран SSH/)).toBeVisible();
	expect(screen.queryByText(/Можно работать с мастерской/)).toBeNull();
	await click('Открыть мастерскую');
	await waitFor(() =>
		expect(commands).toEqual([
			['vps_https', { ...actionArgs, action: { kind: 'open_ssh', review_id } }],
			['vps_https', { ...actionArgs, action: { kind: 'diagnose' } }],
			['vps_connect', { token, operationId }]
		])
	);
});

it('при ответе HTTPS на запрос SSH не запускает перезапуск', async () => {
	respond.mockResolvedValueOnce(shared);
	render(Server, { status: shared, oncancel });
	await click('Открыть через SSH');
	await click('Переключить этот компьютер');
	expect(await screen.findByRole('alert')).toBeVisible();
	expect(commands.map(([name]) => name)).toEqual(['vps_https']);
});

it('отдельно подтверждает продление', async () => {
	const kind = 'renew',
		label = 'Обновить сертификат',
		confirm = 'Обновить и проверить';
	respond.mockResolvedValueOnce(status);
	render(Server, { status: shared, oncancel });
	await click(label);
	expect(commands).toEqual([]);
	await click(confirm);
	await waitFor(() =>
		expect(commands).toEqual([
			[
				'vps_https',
				{ ...actionArgs, action: { kind, review_id, ...(kind === 'renew' && { endpoint }) } }
			]
		])
	);
});
it('при предыдущей неудаче и перезапуске предлагает проверку, после неё отдельное правило', async () => {
	respond.mockResolvedValueOnce(pending);
	render(Server, {
		status: {
			...pending,
			remembered: false,
			ssh_checked: false,
			workstation: 'unchecked',
			actions: ['diagnose'],
			review_id: null
		},
		oncancel
	});
	expect(find('Разрешить в UFW')).toBeNull();
	expect(screen.getByText(/заново.*SSH/)).toBeVisible();
	await click('Проверить ещё раз');
	expect(await screen.findByRole('button', { name: 'Разрешить в UFW' })).toBeVisible();
	expect(commands).toHaveLength(1);
});

it('после нового входа с отказом в правах не возвращается к прежней карточке с приглашением', async () => {
	respond.mockRejectedValueOnce('denied');
	const onbusy = vi.fn();
	render(Server, { status: { ...shared, remembered: false }, oncancel, onbusy });
	await click('Войти по SSH');
	await enterSsh();
	await click('Проверить подключение SSH');
	expect(await screen.findByRole('alert')).toHaveTextContent(/прав/);
	expect(find('Отмена')).toBeNull();
	expect(onbusy).toHaveBeenLastCalledWith(false);
	expect(screen.queryByLabelText('IP сервера')).toBeNull();
	expect(find('Скопировать приглашение')).toBeNull();
});
it('при успешной копии и неподтверждённом HTTPS не выдаёт приглашение и позволяет проверить копию', async () => {
	const after = {
		...pending,
		backup_at: '2026-03-01T12:33:00',
		inspection: null,
		review_id: null,
		actions: ['diagnose'],
		ssh_checked: false
	};
	respond.mockResolvedValueOnce(after);
	render(Server, { status: pending, oncancel });
	await click('Создать копию на VPS');
	expect(await screen.findByText('1 марта 2026, 12:33')).toBeVisible();
	expect(find('Проверить восстановление')).toBeEnabled();
	expect(screen.getByRole('alert')).toHaveTextContent(/время ожидания/);
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Разрешить в UFW')).toBeNull();
});
it('при обрыве запроса не обещает работающий старый адрес после новой проверки сервера', async () => {
	respond.mockRejectedValueOnce('retry');
	render(Server, { status: shared, oncancel });
	await click('Проверить сервер');
	await screen.findByRole('alert');
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Обновить сертификат')).toBeNull();
});
it('при неизвестном ответе не раскрывает прежнее приглашение и не меняет службы', () => {
	render(Server, {
		status: { ...shared, actions: ['diagnose', 'open_ssh', 'renew', 'something_new'] },
		oncancel
	});
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Обновить сертификат')).toBeNull();
});
it('при истёкшем подтверждении запрещает отправку до проверки состояния', async () => {
	vi.useFakeTimers();
	const deadline = Math.floor(Date.now() / 1000) + 5;
	render(Server, {
		status: {
			...shared,
			published: false,
			actions: ['diagnose', 'confirm', 'cancel'],
			https: { ...https, deadline, status: 'pending' }
		},
		oncancel
	});
	const confirm = find('Подтвердить переход')!;
	await fireEvent.click(confirm);
	expect(screen.getByRole('alertdialog')).toBeVisible();
	await vi.advanceTimersByTimeAsync(5100);
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(find('Уточнить состояние')).toBeEnabled();
	expect(commands).toHaveLength(0);
});
it('после смены номера попытки закрывает отчёт с данными старой проверки', async () => {
	const { rerender } = render(Server, { status: pending, oncancel });
	await click('Подробности проверки');
	await click('Журнал этой попытки');
	expect(await screen.findByRole('dialog')).toBeVisible();
	await rerender({ status: { ...pending, support_id: 'f'.repeat(32) }, oncancel });
	expect(screen.queryByRole('dialog')).toBeNull();
});
it('при двойном щелчке отправляет только одно добавление правила с верным источником', async () => {
	const deferred = Promise.withResolvers<typeof shared>();
	respond.mockReturnValueOnce(deferred.promise);
	render(Server, { status: pending, oncancel });
	await click('Подробности проверки');
	expect(screen.getByText(/Правило UFW/)).toHaveTextContent(/добавить.*203\.0\.113\.0\/24/);
	await click('Разрешить в UFW');
	const confirm = await screen.findByRole('button', { name: 'Добавить правило и проверить' });
	await Promise.all([fireEvent.click(confirm), fireEvent.click(confirm)]);
	deferred.resolve(shared);
	await screen.findByRole('button', { name: 'Скопировать приглашение' });
	expect(commands).toHaveLength(1);
});

it('при новом отказе SSH не позволяет отправить прошлое приглашение', async () => {
	respond.mockRejectedValueOnce('ssh_unreachable');
	render(Server, { status: shared, oncancel });
	await click('Проверить сервер');
	await screen.findByRole('alert');
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Обновить сертификат')).toBeNull();
	expect(find('Проверить ещё раз')).toBeEnabled();
});
it('при неизвестном ответе диагностики разрешает только проверку доступа', () => {
	render(Server, {
		status: {
			...shared,
			issue: { ...issue, stage: 'version_2', code: 'new_problem' },
			problem: 'publish_failed'
		},
		oncancel
	});
	expect(find('Скопировать приглашение')).toBeNull();
	expect(find('Обновить сертификат')).toBeNull();
	expect(find('Проверить ещё раз')).toBeEnabled();
});
it('при смене сервера не применяет прежнее подтверждение перезапуска', async () => {
	const { rerender } = render(Server, { status: { ...status, remembered: false }, oncancel });
	await click('Перезапустить сервер');
	await screen.findByRole('alertdialog');
	await rerender({ status: { ...status, operation_id: 'other', ip: '192.0.2.1' }, oncancel });
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(commands).toHaveLength(0);
});

it.each([
	{ issue: { ...issue, code: 'v2' } },
	{ issue: { ...issue, source: 'server' } },
	{ issue: { ...issue, resource: '192.0.2.1:18452' } },
	{ inspection: { ...pending.inspection, addresses_known: false } },
	{ inspection: { ...pending.inspection, addresses: [] } },
	{ https: { ...pending.https, source: '203.0.113.9/24' } },
	{ https: { ...pending.https, bind: '192.0.2.7' } },
	{ https: { ...pending.https, ca_sha256: 'stale' } }
])('при непроверенных условиях №%# не предлагает менять UFW', (change) => {
	render(Server, { status: { ...pending, ...change }, oncancel });
	expect(find('Разрешить в UFW')).toBeNull();
	expect(find('Проверить ещё раз')).toBeEnabled();
});

it('не выводит подтверждение HTTPS, если местный адрес уже изменился', () => {
	render(Server, {
		status: {
			...pending,
			actions: ['diagnose', 'confirm'],
			issue: null,
			problem: null,
			workstation: 'ok',
			inspection: {
				...pending.inspection,
				addresses: [{ address: '192.0.2.8', network: '192.0.2.0/24' }]
			}
		},
		oncancel
	});
	expect(find('Подтвердить доступ')).toBeNull();
	expect(find('Проверить ещё раз')).toBeEnabled();
});

it.each(['host_changed', 'host_unknown'])(
	'после %s и отмены смены SSH не возвращает доверие старому осмотру',
	async (problem) => {
		respond.mockRejectedValueOnce(problem);
		render(Server, { status: shared, oncancel });
		await click('Управление сервером');
		await click('Изменить подключение SSH');
		await enterSsh();
		await click('Проверить подключение SSH');
		await screen.findByRole('alert');
		await click('Отмена');
		expect(find('Скопировать приглашение')).toBeNull();
		expect(find('Обновить сертификат')).toBeNull();
		expect(find('Открыть через SSH')).toBeNull();
		expect(find('Перезапустить сервер')).toBeNull();
		expect(find('Создать копию на VPS')).toBeNull();
		expect(screen.queryByText(shared.code)).toBeNull();
		expect(screen.getByRole('alert')).toHaveTextContent(/ключ/i);
		expect(commands.map(([name]) => name)).toEqual(['vps_probe']);
	}
);

const conflict = {
	...status,
	stage: 'paused' as const,
	actions: [],
	review_id: null,
	problem: 'publish_failed',
	can_reinspect: true,
	inspection: { ...inspection, https_port: 18443 },
	issue: {
		...issue,
		stage: 'port',
		code: 'occupied',
		resource: 'https',
		expected: '8443',
		actual: '18443',
		source: 'server'
	}
};
it.each([true, false])(
	'до записи данных после конфликта на 8443 получает новое согласие, первый запуск %s',
	async (firstRun) => {
		const next = 'a'.repeat(32);
		respond
			.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
			.mockResolvedValueOnce({
				system: 'Ubuntu 24.04',
				free_bytes: 4096,
				remembered: true,
				inspection: conflict.inspection,
				actions: ['install', 'publish'],
				review_id: next,
				support_id
			})
			.mockResolvedValueOnce({ ...status, stage: 'preparing' });
		render(Server, { status: conflict, connecting: true, firstRun, oncancel });
		expect(find('Продолжить установку')).toBeNull();
		expect(screen.getAllByText(/8443.*занят.*18443/)).toHaveLength(1);
		expect(screen.queryByText(/новые приглашения/)).toBeNull();
		await click('Проверить заново');
		await enterSsh();
		await click('Проверить сервер');
		expect(await screen.findByRole('button', { name: 'Использовать 18443' })).toBeEnabled();
		expect(commands[0]?.[1]).not.toHaveProperty('profileId');
		expect(commands[0]?.[1]).toMatchObject({
			token: firstRun ? null : token,
			target: { ip },
			transfer: !firstRun
		});
		if (firstRun) {
			await fireEvent.input(screen.getByLabelText('Логин владельца MyWork'), {
				target: { value: 'owner' }
			});
			await fireEvent.input(screen.getByLabelText('Пароль MyWork'), {
				target: { value: 'example' }
			});
			await click('Использовать 18443');
			await enterNetwork();
		}
		expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
		await click(firstRun ? 'Установить рядом' : 'Перенести и подключиться');
		await waitFor(() =>
			expect(commands[2]).toMatchObject([
				'vps_install',
				{
					operationId,
					approval: { review_id: next, https: firstRun ? { ...endpoint, https_port: 18443 } : null }
				}
			])
		);
		expect(commands.map(([name]) => name)).not.toContain('vps_resume');
	}
);
it('после конфликта владения повторно осматривает цель по SSH без продолжения прежней установки', async () => {
	respond
		.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
		.mockResolvedValueOnce({
			...conflict,
			can_reinspect: false,
			problem: 'occupied',
			issue: { ...issue, stage: 'ownership', code: 'foreign', resource: 'mywork.service' }
		});
	render(Server, {
		status: {
			...conflict,
			problem: 'occupied',
			issue: { ...issue, stage: 'ownership', code: 'foreign', resource: 'mywork.service' }
		},
		connecting: true,
		oncancel
	});
	expect(find('Продолжить установку')).toBeNull();
	await click('Проверить заново');
	await enterSsh();
	await click('Проверить сервер');
	expect(await screen.findByRole('alert')).toHaveTextContent('mywork.service');
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
});
const inspectionConflict = {
	...conflict,
	problem: 'occupied',
	can_reinspect: false,
	verify_staging: true,
	can_cancel: false,
	issue: { ...issue, stage: 'inspect', code: 'conflict', resource: 'staging', source: 'server' }
};
it('после inspect/conflict своей попытки предлагает перепроверку без прямого продолжения', async () => {
	const checked = { ...inspectionConflict, verify_staging: false, issue: null, problem: null };
	respond
		.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
		.mockResolvedValueOnce({ status: checked });
	render(Server, { status: inspectionConflict, connecting: true, oncancel });
	expect(find('Продолжить установку')).toBeNull();
	expect(find('Отменить установку')).toBeNull();
	expect(find('Проверить заново')).toBeEnabled();
	expect(screen.getByRole('alert')).toHaveTextContent('Не удалось завершить проверку сервера');
	await click('Проверить заново');
	await enterSsh();
	await click('Проверить подключение SSH');
	expect(await screen.findByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
	expect(commands[0]?.[1]).toMatchObject({ profileId: operationId, token, transfer: true });
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
});

it.each([
	{ ...inspectionConflict, problem: 'denied' },
	{ ...inspectionConflict, issue: { ...inspectionConflict.issue, code: 'unknown' } },
	{ ...inspectionConflict, issue: { ...inspectionConflict.issue, source: 'workstation' } },
	{ ...inspectionConflict, issue: { ...inspectionConflict.issue, resource: 'empty' } },
	{ ...inspectionConflict, verify_staging: false, can_reinspect: true },
	{ ...inspectionConflict, verify_staging: false },
	{ ...conflict, can_reinspect: false },
	{ ...conflict, stage: 'future', problem: null, issue: null },
	{ ...conflict, issue: { ...issue, stage: 'version_2' } },
	{ ...conflict, issue: null, actions: ['new_command'] },
	{ ...conflict, issue: null, actions: 'broken' }
])(
	'при неподтверждённом состоянии установки №%# доступны только чтение состояния и закрытие',
	async (value) => {
		vi.useFakeTimers();
		render(Server, { status: value as unknown as typeof status, connecting: true, oncancel });
		expect(find('Продолжить установку')).toBeNull();
		expect(find('Отменить установку')).toBeNull();
		expect(find('Проверить заново')).toBeNull();
		expect(find('Проверить состояние')).toBeEnabled();
		await vi.advanceTimersByTimeAsync(5000);
		expect(commands).toHaveLength(0);
	}
);

it.each(['docker', 'ownership', 'port'])(
	'при своей незавершённой установке после ошибки %s проверяет прежний профиль перед продолжением',
	async (stage) => {
		const paused = { ...status, stage: 'paused' as const, actions: [], review_id: null };
		respond
			.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
			.mockResolvedValueOnce({ status: paused })
			.mockResolvedValueOnce({ ...status, stage: 'preparing' });
		render(Server, {
			status: {
				...conflict,
				issue: { ...conflict.issue, stage },
				can_reinspect: false,
				verify_staging: true
			},
			connecting: true,
			oncancel
		});
		expect(find('Продолжить установку')).toBeNull();
		await click('Проверить заново');
		await enterSsh();
		await click('Проверить подключение SSH');
		expect(await screen.findByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
		expect(commands[0]?.[1]).toMatchObject({ profileId: operationId, token, transfer: true });
		expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
		expect(find('Использовать 18443')).toBeNull();
		await click('Продолжить установку');
		await waitFor(() => expect(commands[2]).toEqual(['vps_resume', { operationId, token }]));
	}
);
it('при отказе активации из-за порта повторяет только проверку своего переноса без отмены', async () => {
	const stopped = { ...conflict, can_cancel: false, can_reinspect: false, verify_staging: true };
	const checked = { ...stopped, verify_staging: false, problem: null, issue: null };
	respond
		.mockResolvedValueOnce({ operation_id: operationId, known: true, fingerprint: 'SHA256:test' })
		.mockResolvedValueOnce({ status: checked })
		.mockResolvedValueOnce({ ...checked, stage: 'preparing' });
	render(Server, { status: stopped, connecting: true, oncancel });
	expect(find('Отменить установку')).toBeNull();
	expect(find('Продолжить установку')).toBeNull();
	expect(screen.getByRole('alert')).toHaveTextContent('Освободите порт 8443');
	expect(screen.getByRole('alert')).not.toHaveTextContent('18443');
	await click('Проверить заново');
	await enterSsh();
	await click('Проверить подключение SSH');
	expect(await screen.findByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
	expect(find('Отменить установку')).toBeNull();
	expect(commands[0]?.[1]).toMatchObject({ profileId: operationId, token, transfer: true });
	await click('Продолжить установку');
	await waitFor(() => expect(commands[2]).toEqual(['vps_resume', { operationId, token }]));
	expect(find('Отменить установку')).toBeNull();
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check', 'vps_resume']);
});
it('при известном отказе активации сохраняет завершение текущего переноса', () => {
	render(Server, {
		status: {
			...conflict,
			can_reinspect: false,
			problem: 'check_failed',
			issue: { ...conflict.issue, stage: 'activate', code: 'verify' }
		},
		connecting: true,
		oncancel
	});
	expect(find('Продолжить установку')).toBeEnabled();
	expect(find('Проверить заново')).toBeNull();
});
it('при изменившемся согласии повторно проверяет только подтверждённую пустую цель', () => {
	render(Server, {
		status: {
			...conflict,
			problem: 'wrong_server',
			issue: { ...conflict.issue, stage: 'approval', code: 'changed' }
		},
		connecting: true,
		oncancel
	});
	expect(find('Продолжить установку')).toBeNull();
	expect(find('Проверить заново')).toBeEnabled();
});

it('в подтверждении UFW за маршрутизатором различает адрес коллег и назначение правила', async () => {
	const bind = '192.0.2.9';
	render(Server, {
		status: {
			...pending,
			inspection: {
				...pending.inspection,
				addresses: [{ address: bind, network: '192.0.2.0/24' }]
			},
			https: { ...pending.https, bind }
		},
		oncancel
	});
	await click('Разрешить в UFW');
	const dialog = await screen.findByRole('alertdialog');
	expect(dialog).toHaveTextContent(/одно входящее правило.*сетев.*экран.*Ubuntu/i);
	expect(dialog).toHaveTextContent(
		/203\.0\.113\.0\/24.*TCP.*192\.0\.2\.9:18452.*Адрес для коллег.*203\.0\.113\.44:18452/
	);
	expect(commands).toHaveLength(0);
});
