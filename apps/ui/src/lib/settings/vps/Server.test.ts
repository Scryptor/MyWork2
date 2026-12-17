import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import Server from './Server.svelte';

const operationId = 'synthetic-id';
const status = {
	operation_id: operationId,
	ip: '203.0.113.44',
	stage: 'ready' as const,
	remembered: true,
	published: false,
	version: '0.0.1',
	free_bytes: 4096
};
const shared = {
	...status,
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

it('предлагает доступ коллег отдельно, после отказа проверки не скрывает работающее соединение', async () => {
	respond.mockRejectedValueOnce('publish_failed').mockResolvedValueOnce(shared);
	render(Server, { status, oncancel });
	expect(screen.queryByRole('button', { name: 'Скопировать приглашение' })).toBeNull();
	await click('Включить доступ коллег');
	expect(await screen.findByRole('alert')).toHaveTextContent('HTTPS');
	expect(screen.getByText(status.ip)).toBeVisible();
	await click('Включить доступ коллег');
	expect(await screen.findByText(shared.address)).toBeVisible();
	expect(screen.getByText(shared.code)).toBeVisible();
	expect(screen.queryByText('База на VPS')).toBeNull();
	expect(screen.getByRole('region', { name: 'Доступ коллег' })).toHaveTextContent(shared.address);
	expect(screen.getByRole('region', { name: 'Резервные копии' })).toHaveTextContent('03:00');
	expect(commands).toEqual(
		Array(2).fill([
			'vps_publish',
			{ supportId: expect.stringMatching(/^[a-f0-9]{32}$/), token, operationId }
		])
	);
});

it('копирует только приглашение, по отдельному запросу сохраняет сертификат, не меняет доверие ОС', async () => {
	const writeText = vi.fn().mockResolvedValue(undefined);
	const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
	Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
	try {
		respond.mockResolvedValueOnce(true);
		render(Server, { status: shared, oncancel });
		await click('Скопировать приглашение');
		expect(writeText).toHaveBeenCalledWith(shared.invitation);
		expect(commands).toEqual([]);
		expect(screen.queryByRole('button', { name: 'Сохранить сертификат' })).toBeNull();
		await click('Вход через браузер');
		await click('Сохранить сертификат');
		expect(await screen.findByText(/Связка ключей/)).toBeVisible();
		expect(commands).toEqual([['vps_export_certificate', { token, operationId }]]);
		expect(screen.getByText(/Windows/)).toBeVisible();
		expect(screen.getByText(/Linux/)).toBeVisible();
	} finally {
		if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard);
		else Reflect.deleteProperty(navigator, 'clipboard');
	}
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

it('для команды продолжения берёт текущий сеанс и показывает только проверенный итог', async () => {
	respond
		.mockResolvedValueOnce({ ...status, problem: 'publish_failed' })
		.mockResolvedValueOnce(null);
	render(Server, { status: { ...status, stage: 'paused' }, oncancel, connecting: true });
	setToken('test-next', false, 1);
	await click('Продолжить установку');
	expect(await screen.findByRole('alert')).toHaveTextContent('HTTPS');
	await click('Открыть мастерскую');
	await waitFor(() =>
		expect(commands).toEqual([
			['vps_resume', { token: 'test-next', operationId }],
			['vps_connect', { token: 'test-next', operationId }]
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
	expect(commands).toEqual([]);
	await click('Остановить и перенести');
	await waitFor(() => expect(commands).toEqual([['vps_return_local', { token, operationId }]]));
});

it('при подключении после переноса ещё не предлагает обратный перенос', () => {
	render(Server, { status: shared, oncancel, connecting: true });
	expect(screen.queryByRole('button', { name: 'Вернуться на этот компьютер' })).toBeNull();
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
	expect(screen.getByRole('button', { name: 'Продолжить установку' })).toBeEnabled();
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
		.mockResolvedValueOnce({ system: 'Ubuntu 24.04', free_bytes: 4096, remembered: true });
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
	expect(screen.getByRole('button', { name: 'Установить' })).toBeDisabled();
	expect(commands.map(([name]) => name)).toEqual(['vps_probe', 'vps_check']);
	expect(commands[0]?.[1]).toMatchObject({
		token: null,
		target: { ip: status.ip },
		transfer: false
	});
	expect(commands[0]?.[1]).not.toHaveProperty('profileId');
});
