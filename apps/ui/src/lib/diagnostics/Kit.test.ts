import { mockIPC } from '@tauri-apps/api/mocks';
import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import type { DiagnosticPage } from '$api/DiagnosticPage';
import type { Permission } from '$api/Permission';
import { listDiagnostics } from '#lib/api/diagnostics.js';
import { clearToken, setToken } from '#lib/api/session.js';
import { app, type AppData } from '#lib/app/context.svelte.js';
import { user } from '#lib/app/fixtures.test-helper.js';
import { resetSession } from '#lib/app/session-reset.js';
import { fakeDesktop, leaveDesktop } from '#lib/platform/fake-desktop.js';
import type { DiagnosticStatus } from '#lib/platform/network.js';
import DiagnosticNetwork from '#lib/settings/DiagnosticNetwork.svelte';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { receipt } from './examples.test-helper.js';
import { inbox, openDiagnostics } from './inbox.svelte.js';
import Inbox from './Inbox.svelte';

vi.mock('#lib/api/diagnostics.js', () => ({
	listDiagnostics: vi.fn(async () => ({ total: 0, items: [], waiting: [] }))
}));

const kit = { version: '0.2.0', sha256: 'bc'.repeat(32), size: 41329608, signed: false };
const adapter = { ip: '192.168.248.19', mask: '255.255.255.0', interface_id: null };
const enabled: DiagnosticStatus = {
	adapters: [adapter],
	config: { adapter, receive: true, share: true, port: 37410 },
	page_url: 'http://192.168.248.19:37410/',
	receive_address: '192.168.248.19:8443',
	code: '1234 ABCD 5678 CDEF',
	fingerprint: '1234ABCD5678CDEF'.repeat(4),
	package: kit,
	problem: null,
	package_problem: null
};
const manager: Permission[] = ['settings_manage', 'users_manage'];
const token = 'diagnostics-host-test';
const button = (name: string) => screen.getByRole('button', { name });
const setupRights = (permissions: Permission[], open = false) =>
	app.set({
		me: user({ permissions: ['orders_edit', ...permissions], open_mode: open }),
		points: [],
		statuses: [],
		server: {} as AppData['server'],
		settings: {} as AppData['settings']
	});

function desktop(mode = 'host', permissions = manager, open = false) {
	fakeDesktop();
	setToken(token, false, 1);
	setupRights(permissions, open);
	const actions = {
		status: vi.fn().mockResolvedValue(enabled),
		open: vi.fn().mockResolvedValue(undefined),
		kit: vi.fn().mockResolvedValue(kit),
		save: vi.fn().mockResolvedValue(null),
		update: vi.fn().mockResolvedValue(kit)
	};
	mockIPC((command, args) => {
		switch (command) {
			case 'network_status':
				return mode === 'host'
					? {
							mode,
							port: 8443,
							addresses: [enabled.receive_address],
							code: 'ABCD',
							discoverable: true
						}
					: mode === 'client'
						? { mode, address: '10.0.0.3:8443', code: 'ABCD' }
						: { mode, problem: null };
			case 'open_diagnostics_page':
				return actions.open(args);
			case 'diagnostics_status':
				return actions.status(args);
			case 'diagnostics_kit':
				return actions.kit();
			case 'export_diagnostics_kit':
				return actions.save(args);
			case 'update_diagnostics_kit':
				return actions.update();
			default:
				throw new Error('Неожиданная команда ' + command);
		}
	});
	return actions;
}

async function order() {
	render(Inbox, { canMove: false }, { wrapper: Tooltip.Provider });
	openDiagnostics(71);
	return await screen.findByRole('dialog', { name: 'Диагностика ПК · заказ № 71' });
}

afterEach(() => {
	vi.mocked(listDiagnostics).mockReset();
	resetSession();
	clearToken();
	leaveDesktop();
});

it.each(['браузер', 'настольная программа без комплекта'])(
	'%s даёт прямую ссылку, инструкцию и ручной импорт',
	async (mode) => {
		if (mode !== 'браузер') desktop().kit.mockResolvedValue(null);
		const modal = await order();
		expect(await screen.findByRole('link', { name: 'Скачать ZIP' })).toHaveAttribute(
			'href',
			'https://github.com/Scryptor/MyWork2/releases/download/v3.0.0/MyWorkDiagnostics-0.2.0-win-x64-trial.zip'
		);
		expect(screen.getByRole('link', { name: 'Как пользоваться' })).toHaveAttribute(
			'href',
			'https://github.com/Scryptor/MyWork2/wiki/Диагностика-ПК'
		);
		expect(modal).toHaveTextContent('MyWork Diagnostics 0.2.0');
		expect(modal).toHaveTextContent(/Windows x64/);
		expect(modal).toHaveTextContent(/без подписи/);
		expect(modal).toHaveTextContent(/распакуйте/i);
		expect(modal).toHaveTextContent('MyWorkDiagnostics.exe');
		expect(button('Загрузить .mwdiag')).toBeEnabled();
		expect(screen.queryByRole('button', { name: 'Сохранить на флешку' })).toBeNull();
		if (mode === 'браузер') {
			await userEvent.click(button('По сети'));
			expect(modal).toHaveTextContent('Настройки → Сеть → Диагностика ПК');
			expect(screen.queryByRole('img')).toBeNull();
		}
	}
);

it('на рабочем месте извлекает папку или сохраняет ZIP, отмена не показывает прошлый путь', async () => {
	const api = desktop('client');
	const modal = await order();
	api.save.mockResolvedValueOnce('/USB/MyWorkDiagnostics');
	await userEvent.click(await screen.findByRole('button', { name: 'Сохранить на флешку' }));
	expect(api.save).toHaveBeenCalledWith({ unpack: true });
	await screen.findByText(/\/USB\/MyWorkDiagnostics/);
	await userEvent.click(button('Скачать ZIP'));
	expect(api.save).toHaveBeenLastCalledWith({ unpack: false });
	expect(modal).not.toHaveTextContent('/USB/');
	expect(screen.queryByRole('alert')).toBeNull();
	api.save.mockRejectedValueOnce(new Error('Выберите другую папку.'));
	await userEvent.click(button('Сохранить на флешку'));
	expect(await screen.findByRole('alert')).toHaveTextContent('Выберите другую папку.');
	expect(button('Сохранить на флешку')).toBeEnabled();
});

it('проверяет обновления по запросу и после ошибки оставляет доступную копию', async () => {
	const api = desktop('local');
	const modal = await order();
	const update = await screen.findByRole('button', { name: 'Проверить обновления' });
	expect(api.update).not.toHaveBeenCalled();
	expect(update).toHaveAccessibleDescription(/MyWork Diagnostics/);
	await userEvent.click(update);
	expect(await screen.findByText(/актуальная версия/i)).toBeVisible();
	api.update.mockResolvedValueOnce({ ...kit, version: '0.2.1', sha256: 'ad'.repeat(32) });
	await userEvent.click(update);
	await waitFor(() => expect(modal).toHaveTextContent('MyWork Diagnostics 0.2.1'));
	expect(modal).toHaveTextContent(/установлена версия 0.2.1/i);
	api.update.mockRejectedValueOnce(new Error('Нет связи с GitHub.'));
	await userEvent.click(update);
	expect(await screen.findByRole('alert')).toHaveTextContent('Нет связи с GitHub.');
	expect(modal).toHaveTextContent('MyWork Diagnostics 0.2.1');
	expect(button('Сохранить на флешку')).toBeEnabled();
});

it.each([
	['client', manager, false],
	['local', manager, false],
	['host', ['settings_manage'], false],
	['host', ['users_manage'], false],
	['host', manager, true]
] as [string, Permission[], boolean][])(
	'не запрашивает адреса при режиме %s, правах %j, открытом доступе %s',
	async (mode, permissions, open) => {
		const api = desktop(mode, permissions, open);
		const modal = await order();
		await userEvent.click(await screen.findByRole('button', { name: 'По сети' }));
		await screen.findByText(/Настройки → Сеть → Диагностика ПК/);
		expect(modal).not.toHaveTextContent(adapter.ip);
		expect(screen.queryByRole('img')).toBeNull();
		expect(api.status).not.toHaveBeenCalled();
	}
);

it('на главном ПК показывает QR и адрес получателя, после отключения страницы убирает только её ссылку', async () => {
	const api = desktop();
	const modal = await order();
	await userEvent.click(await screen.findByRole('button', { name: 'По сети' }));
	expect(await screen.findByRole('img', { name: /QR-код страницы скачивания/ })).toBeVisible();
	expect(api.status).toHaveBeenCalledWith({ token });
	expect(modal).toHaveTextContent(enabled.page_url!);
	expect(modal).toHaveTextContent(enabled.receive_address!);
	expect(modal).toHaveTextContent(enabled.code);
	api.status.mockResolvedValueOnce({
		...enabled,
		config: { ...enabled.config, share: false },
		page_url: null
	});
	await userEvent.click(button('Обновить состояние'));
	await waitFor(() => expect(modal).not.toHaveTextContent(enabled.page_url!));
	expect(modal).toHaveTextContent(enabled.receive_address!);
	expect(screen.queryByRole('img')).toBeNull();
	api.status.mockRejectedValueOnce(new Error('Главный компьютер недоступен.'));
	await userEvent.click(button('Обновить состояние'));
	await screen.findByText(/Главный компьютер недоступен/);
	expect(modal).not.toHaveTextContent(adapter.ip);
	expect(modal).not.toHaveTextContent(enabled.code);
	expect(modal).toHaveTextContent('Настройки → Сеть → Диагностика ПК');
});

it('при отзыве права не показывает даже запоздавшие адреса локальной раздачи', async () => {
	const api = desktop();
	const modal = await order();
	await userEvent.click(await screen.findByRole('button', { name: 'По сети' }));
	await screen.findByText(enabled.page_url!);
	const pending = Promise.withResolvers<DiagnosticStatus>();
	api.status.mockReturnValueOnce(pending.promise);
	await userEvent.click(button('Обновить состояние'));
	await waitFor(() => expect(api.status).toHaveBeenCalledTimes(2));
	setupRights([]);
	pending.resolve(enabled);
	await waitFor(() => expect(modal).not.toHaveTextContent(adapter.ip));
	expect(modal).not.toHaveTextContent(enabled.code);
	expect(screen.queryByRole('img')).toBeNull();
});

it('открывает страницу только через хост и при отказе убирает адрес и QR-код', async () => {
	const api = desktop();
	const modal = await order();
	await userEvent.click(await screen.findByRole('button', { name: 'По сети' }));
	await screen.findByText(enabled.page_url!);
	const user = userEvent.setup();
	await user.click(button('Скопировать ссылку'));
	expect(await navigator.clipboard.readText()).toBe(enabled.page_url);
	api.open.mockRejectedValueOnce(new Error('Страница скачивания выключена.'));
	await user.click(button('Открыть страницу'));
	expect(api.open).toHaveBeenCalledWith({ token });
	await screen.findByText('Страница скачивания выключена.');
	expect(modal).not.toHaveTextContent(enabled.page_url!);
	expect(screen.queryByRole('img')).toBeNull();
});

it('для локальной базы подсказывает, как открыть доступ с главного компьютера и вернуть отчёт файлом', async () => {
	desktop('local');
	const modal = await order();
	await userEvent.click(await screen.findByRole('button', { name: 'По сети' }));
	const guide = await within(modal).findByRole('region', { name: 'По сети' });
	await waitFor(() => expect(guide).toHaveTextContent('Сеть → Другой компьютер'));
	expect(guide).toHaveTextContent(/«Принимать отчёты».*только.*по сети/);
	expect(guide).toHaveTextContent('файл .mwdiag');
});

const updated = { ...kit, version: '0.2.1', sha256: 'ad'.repeat(32) };

it('обновление из входящих меняет версию и сумму в открытых настройках без потери черновика', async () => {
	const api = desktop();
	render(DiagnosticNetwork, {}, { wrapper: Tooltip.Provider });
	await screen.findByText(kit.sha256);
	const port = screen.getByRole('textbox', { name: 'Порт страницы' });
	await userEvent.clear(port);
	await userEvent.type(port, '37411');
	api.update.mockResolvedValueOnce(updated);
	render(Inbox, { canMove: false }, { wrapper: Tooltip.Provider });
	openDiagnostics();
	const modal = await screen.findByRole('dialog', { name: 'Входящие диагностики' });
	await userEvent.click(within(modal).getByRole('button', { name: 'Проверить компьютер' }));
	await userEvent.click(await within(modal).findByRole('button', { name: 'Проверить обновления' }));
	await within(modal).findByText(/Установлена версия 0.2.1/);
	await userEvent.keyboard('{Escape}');
	await waitFor(() => expect(modal).not.toBeInTheDocument());
	expect(screen.getByText(updated.sha256)).toBeVisible();
	expect(screen.getByText(/Версия 0.2.1/)).toBeVisible();
	expect(screen.queryByText(kit.sha256)).toBeNull();
	expect(port).toHaveValue('37411');
	expect(screen.getByText(enabled.page_url!)).toBeVisible();
	expect(api.status).toHaveBeenCalledTimes(1);
});

it('при возвращении на вкладку получает результат обновления, начатого до переключения', async () => {
	const api = desktop('client');
	const result = Promise.withResolvers<typeof kit>();
	api.update.mockReturnValueOnce(result.promise);
	const modal = await order();
	await userEvent.click(await screen.findByRole('button', { name: 'Проверить обновления' }));
	await userEvent.click(screen.getByRole('tab', { name: /Входящие всей мастерской/ }));
	await userEvent.click(screen.getByRole('tab', { name: 'Этот заказ' }));
	await screen.findByText('MyWork Diagnostics 0.2.0');
	result.resolve(updated);
	await waitFor(() => expect(modal).toHaveTextContent('MyWork Diagnostics 0.2.1'));
	expect(api.update).toHaveBeenCalledTimes(1);
});

it('запоздавший ответ настроек не возвращает сумму старой сборки после установки', async () => {
	const api = desktop();
	const reply = Promise.withResolvers<DiagnosticStatus>();
	api.status.mockReturnValueOnce(reply.promise);
	api.update.mockResolvedValueOnce(updated);
	render(DiagnosticNetwork, {}, { wrapper: Tooltip.Provider });
	await waitFor(() => expect(api.status).toHaveBeenCalledTimes(1));
	const modal = await order();
	await userEvent.click(await within(modal).findByRole('button', { name: 'Проверить обновления' }));
	await within(modal).findByText(/Установлена версия 0.2.1/);
	reply.resolve(enabled);
	await userEvent.keyboard('{Escape}');
	await waitFor(() => expect(modal).not.toBeInTheDocument());
	expect(await screen.findByText(updated.sha256)).toBeVisible();
	expect(screen.queryByText(kit.sha256)).toBeNull();
});

it('после получения комплекта открытая подсказка о раздаче больше не сообщает об отсутствии ZIP', async () => {
	const api = desktop();
	api.kit.mockResolvedValue(null);
	api.status.mockResolvedValue({
		...enabled,
		package: null,
		package_problem: 'Нет проверенного комплекта.'
	});
	api.update.mockResolvedValueOnce(updated);
	const modal = await order();
	await userEvent.click(await screen.findByRole('button', { name: 'По сети' }));
	await screen.findByText(/Пока на странице доступна только инструкция/);
	await userEvent.click(button('Проверить обновления'));
	await screen.findByText(/Установлена версия 0.2.1/);
	expect(modal).not.toHaveTextContent('Пока на странице доступна только инструкция');
	expect(modal).toHaveTextContent(enabled.page_url!);
	expect(api.status).toHaveBeenCalledTimes(1);
});

it('при обновлении списка сохраняет блокировку повторной записи и показывает путь к папке', async () => {
	const api = desktop();
	const saving = Promise.withResolvers<string>();
	api.save.mockReturnValueOnce(saving.promise);
	await order();
	await userEvent.click(await screen.findByRole('button', { name: 'Сохранить на флешку' }));
	const page = Promise.withResolvers<DiagnosticPage>();
	vi.mocked(listDiagnostics).mockReturnValueOnce(page.promise);
	await userEvent.click(button('Обновить'));
	page.resolve({ total: 0, items: [], waiting: [] });
	expect(await screen.findByRole('button', { name: 'Сохранить на флешку' })).toBeDisabled();
	expect(button('Скачать ZIP')).toBeDisabled();
	await userEvent.click(button('Скачать ZIP'));
	expect(api.save).toHaveBeenCalledTimes(1);
	saving.resolve('/USB/MyWorkDiagnostics');
	expect(await screen.findByText(/\/USB\/MyWorkDiagnostics/)).toBeVisible();
	expect(button('Сохранить на флешку')).toBeEnabled();
});

it('ошибка записи ZIP видна после сворачивания инструкции при поступлении первого отчёта', async () => {
	const api = desktop();
	const saving = Promise.withResolvers<string>();
	api.save.mockReturnValueOnce(saving.promise);
	await order();
	await userEvent.click(await screen.findByRole('button', { name: 'Скачать ZIP' }));
	const row = { receipt: receipt(3), suggested_order_id: 71, latest_revision: 1 };
	vi.mocked(listDiagnostics).mockImplementation(async (query) =>
		query?.order_id
			? { total: 0, items: [], waiting: [row] }
			: { total: 1, items: [row], waiting: [] }
	);
	await inbox.refresh(false);
	const toggle = await screen.findByRole('button', { name: 'Проверить компьютер' });
	expect(toggle).toHaveAttribute('aria-expanded', 'false');
	saving.reject(new Error('Флешка недоступна.'));
	expect(await screen.findByRole('alert')).toHaveTextContent('Флешка недоступна.');
	await userEvent.click(toggle);
	expect(await screen.findByRole('button', { name: 'Скачать ZIP' })).toBeEnabled();
});

it('при закрытом окне сообщает об успешной записи только в текущем сеансе', async () => {
	const api = desktop();
	const saving = Promise.withResolvers<string>();
	api.save.mockReturnValueOnce(saving.promise);
	await order();
	await userEvent.click(await screen.findByRole('button', { name: 'Скачать ZIP' }));
	await userEvent.keyboard('{Escape}');
	saving.resolve('/USB/Diagnostics.zip');
	await waitFor(() =>
		expect(toast.items.some((item) => item.message.includes('/USB/Diagnostics.zip'))).toBe(true)
	);
	resetSession();
	expect(toast.items).toHaveLength(0);
});

it('после выхода сотрудника поздний путь не попадает в окно и уведомления следующего сеанса', async () => {
	const api = desktop();
	const saving = Promise.withResolvers<string>();
	api.save.mockReturnValueOnce(saving.promise);
	const previous = render(Inbox, { canMove: false }, { wrapper: Tooltip.Provider });
	openDiagnostics(71);
	await userEvent.click(await screen.findByRole('button', { name: 'Скачать ZIP' }));
	resetSession();
	previous.unmount();
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	setToken('new-test-session', false, 2);
	const modal = await order();
	saving.resolve('/USB/Private.zip');
	expect(await screen.findByRole('button', { name: 'Скачать ZIP' })).toBeEnabled();
	expect(modal).not.toHaveTextContent('/USB/Private.zip');
	expect(toast.items).toHaveLength(0);
});
