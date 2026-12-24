import { mockIPC } from '@tauri-apps/api/mocks';
import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { fakeDesktop, leaveDesktop } from '#lib/platform/fake-desktop.js';
import type { DiagnosticStatus } from '#lib/platform/network.js';
import Network from './NetworkHarness.test-helper.svelte';

const adapter = { ip: '192.168.248.19', mask: '255.255.255.0', interface_id: Array(32).fill(1) };
const extra = { ip: '10.1.0.7', mask: '255.255.0.0', interface_id: Array(32).fill(2) };
const host = {
	mode: 'host',
	addresses: [adapter.ip + ':8443'],
	port: 8443,
	code: 'ABCD',
	discoverable: true
};
const enabled: DiagnosticStatus = {
	adapters: [adapter, extra],
	config: { adapter, receive: true, share: true, port: 37410 },
	page_url: 'http://192.168.248.19:37410/',
	receive_address: '192.168.248.19:8443',
	code: '1234 ABCD 5678 CDEF',
	fingerprint: '1234ABCD5678CDEF'.repeat(4),
	package: { version: '0.2.0', sha256: 'bc'.repeat(32), size: 41329608, signed: false },
	problem: null,
	package_problem: null
};

const title = 'Диагностика ПК';
const token = 'diagnostics-host-test';
const button = (name: string) => screen.getByRole('button', { name });
const choose = async () => userEvent.click(await screen.findByRole('button', { name: title }));
const save = () => button('Применить настройки');
const copy = () => button('Скопировать ссылку');
const input = () => screen.getByRole('textbox', { name: 'Порт страницы' });

beforeAll(() => {
	// jsdom не прокручивает выпадающий список bits-ui при навигации с клавиатуры.
	Element.prototype.scrollIntoView ??= () => {};
});

function show(status: DiagnosticStatus = enabled, online: unknown = host, manage = true) {
	fakeDesktop();
	setToken(token, false, 1);
	const actions = {
		update: vi.fn().mockResolvedValue(status.package),
		configure: vi.fn().mockResolvedValue(status),
		install: vi.fn().mockResolvedValue(null),
		open: vi.fn().mockResolvedValue(undefined),
		status: vi.fn().mockResolvedValue(status)
	};
	mockIPC((command, args) => {
		switch (command) {
			case 'network_status':
				return online;
			case 'update_diagnostics_kit':
				return actions.update();
			case 'diagnostics_status':
				return actions.status(args);
			case 'configure_diagnostics':
				return actions.configure(args);
			case 'install_diagnostics_package':
				return actions.install(args);
			case 'open_diagnostics_page':
				return actions.open(args);
			default:
				return null;
		}
	});
	const view = render(Network, { settings: true, manage });
	return { ...actions, view };
}

afterEach(() => {
	clearToken();
	leaveDesktop();
});

it('на хосте показывает фактические адреса, код для сверки и проверенный архив', async () => {
	const api = show();
	const user = userEvent.setup();
	await choose();
	expect(await screen.findByText(enabled.code)).toBeVisible();
	expect(screen.getByText(enabled.fingerprint)).toBeVisible();
	expect(screen.getByText(enabled.receive_address!)).toBeVisible();
	expect(screen.getByText(enabled.page_url!)).toBeVisible();
	expect(screen.getByText(enabled.package!.sha256)).toBeVisible();
	expect(screen.getByText(/41,3 МБ/)).toBeVisible();
	expect(screen.getByText(/без цифровой подписи/i)).toBeVisible();
	expect(input()).toHaveValue('37410');
	expect(copy()).toBeEnabled();
	expect(api.status).toHaveBeenCalledWith({ token });
	await user.click(copy());
	expect(await navigator.clipboard.readText()).toBe(enabled.page_url);
	expect(copy().closest('section[aria-label="Страница скачивания"]')).toHaveTextContent(
		'Ссылка скопирована'
	);
	await user.click(button('Открыть страницу'));
	await waitFor(() => expect(api.open).toHaveBeenCalledWith({ token }));
	expect(save()).toBeDisabled();
});

it('предлагает выбрать адрес явно, сохраняет маску и отправляет только два разрешения и порт', async () => {
	const config = { ...enabled.config, adapter: null };
	const api = show({
		...enabled,
		config,
		page_url: null,
		receive_address: null,
		problem: 'Выберите адрес главного компьютера.'
	});
	await choose();
	expect(await screen.findByText('Выберите адрес главного компьютера.')).toBeVisible();
	expect(input()).toHaveValue('37410');
	expect(copy()).toBeDisabled();
	expect(save()).toBeDisabled();
	const list = screen.getByRole('combobox', { name: 'Сеть мастерской' });
	list.focus();
	await userEvent.keyboard('{Enter}{End}{Enter}');
	expect(list).toHaveTextContent(extra.ip);
	await userEvent.click(screen.getByRole('switch', { name: /Принимать отчёты/ }));
	await userEvent.clear(input());
	await userEvent.type(input(), '65536');
	expect(save()).toBeDisabled();
	await userEvent.clear(input());
	await userEvent.type(input(), '37411');
	api.configure.mockResolvedValueOnce({
		...enabled,
		config: { adapter: extra, receive: false, share: true, port: 37411 },
		page_url: 'http://10.1.0.7:37411/',
		receive_address: null
	});
	await userEvent.click(save());
	expect(api.configure).toHaveBeenCalledWith({
		token,
		config: { adapter: extra, receive: false, share: true, port: 37411 }
	});
	expect(await screen.findByText('http://10.1.0.7:37411/')).toBeVisible();
	expect(screen.queryByText(enabled.code)).toBeNull();
	expect(screen.getByText('Настройки применены')).toBeVisible();
	await userEvent.click(screen.getByRole('switch', { name: /Страница скачивания/ }));
	expect(screen.queryByText('Настройки применены')).toBeNull();
	expect(input()).toBeDisabled();
	expect(save()).toBeEnabled();
});

it('после смены адаптера с тем же адресом и маской требует явного выбора', async () => {
	const replacement = { ...adapter, interface_id: Array(32).fill(3) };
	const api = show({
		...enabled,
		adapters: [replacement],
		page_url: null,
		receive_address: null,
		problem: 'Сеть изменилась.'
	});
	await choose();
	await screen.findByText('Сеть изменилась.');
	const list = screen.getByRole('combobox', { name: 'Сеть мастерской' });
	expect(list).not.toHaveTextContent(adapter.ip);
	expect(save()).toBeDisabled();
	list.focus();
	await userEvent.keyboard('{Enter}{Home}{Enter}');
	expect(save()).toBeEnabled();
	await userEvent.click(save());
	expect(api.configure).toHaveBeenCalledWith({
		token,
		config: { ...enabled.config, adapter: replacement }
	});
});

it('при конфликте сохраняет рабочую ссылку и введённое значение, а выбор ZIP оставляет хосту', async () => {
	const api = show({ ...enabled, package: null, package_problem: 'Выберите исходный ZIP.' });
	await choose();
	await screen.findByText('Выберите исходный ZIP.');
	expect(copy()).toBeEnabled();
	await userEvent.click(button('Выбрать ZIP'));
	expect(api.install).toHaveBeenCalledWith({ token });
	api.install.mockResolvedValueOnce(enabled);
	await userEvent.click(button('Выбрать ZIP'));
	expect(await screen.findByText(enabled.package!.sha256)).toBeVisible();
	const error = 'Порт 8443 уже занят. Попробуйте 37411.';
	api.configure.mockRejectedValueOnce(new Error(error));
	await userEvent.clear(input());
	await userEvent.type(input(), '8443');
	await userEvent.click(save());
	expect(await screen.findByText(error)).toBeVisible();
	expect(screen.getByText(enabled.page_url!)).toBeVisible();
	expect(input()).toHaveValue('8443');
	expect(save()).toBeEnabled();
	await userEvent.click(button('Обновить состояние'));
	await waitFor(() => expect(input()).toHaveValue('37410'));
});

it.each([
	[host, false],
	[{ mode: 'client', address: '10.0.0.3:8443', code: 'ABCD' }, true],
	[{ mode: 'local', problem: null }, true]
] as const)('нет действий на клиенте, вне хоста и без прав %o', async (mode, manage) => {
	const api = show(enabled, mode, manage);
	await screen.findByText('Что хотите подключить?');
	await screen.findByRole('button', { name: 'Телефон' });
	expect(screen.queryByRole('button', { name: title })).toBeNull();
	expect(api.status).not.toHaveBeenCalled();
});

it('показывает ошибку отзыва прав и очищает устаревшие адреса', async () => {
	const api = show();
	await choose();
	await screen.findByText(enabled.code);
	api.status.mockRejectedValueOnce(new Error('Войдите как администратор'));
	await userEvent.click(button('Обновить состояние'));
	expect(await screen.findByText('Войдите как администратор')).toBeVisible();
	expect(screen.queryByText(enabled.page_url!)).toBeNull();
	expect(screen.queryByText(enabled.code)).toBeNull();
});

it('в настройках QR соответствует действующей странице, обновление комплекта сохраняет правки порта', async () => {
	const api = show();
	await choose();
	const qr = await screen.findByRole('img', { name: /QR-код страницы скачивания/ });
	expect(qr).toBeVisible();
	await userEvent.clear(input());
	await userEvent.type(input(), '37411');
	const changed = { ...enabled.package!, version: '0.2.1', sha256: 'ad'.repeat(32) };
	api.update.mockResolvedValueOnce(changed);
	api.status.mockResolvedValueOnce({ ...enabled, package: changed });
	await userEvent.click(button('Проверить обновления'));
	await screen.findByText(changed.sha256);
	expect(screen.getByText(/установлена версия 0.2.1/i)).toBeVisible();
	expect(input()).toHaveValue('37411');
	expect(save()).toBeEnabled();
	api.status.mockResolvedValueOnce({ ...enabled, package: changed, page_url: null });
	await userEvent.click(button('Обновить состояние'));
	await waitFor(() => expect(qr).not.toBeInTheDocument());
	expect(screen.queryByText(enabled.page_url!)).toBeNull();
	expect(copy()).toBeDisabled();
});

it('при отзыве разрешения во время обновления убирает прежний QR и код получателя', async () => {
	const api = show();
	await choose();
	await screen.findByText(enabled.page_url!);
	api.status.mockRejectedValueOnce(new Error('Войдите как администратор'));
	await userEvent.click(button('Проверить обновления'));
	await screen.findByText('Войдите как администратор');
	expect(screen.queryByText(enabled.page_url!)).toBeNull();
	expect(screen.queryByText(enabled.code)).toBeNull();
	expect(screen.queryByRole('img', { name: /QR-код страницы скачивания/ })).toBeNull();
});

it('при ошибке обновления оставляет доступную сборку и сохраняет введённый порт', async () => {
	const api = show();
	await choose();
	await screen.findByText(enabled.page_url!);
	await userEvent.clear(input());
	await userEvent.type(input(), '37411');
	api.update.mockRejectedValueOnce(new Error('Связь с GitHub прервана'));
	await userEvent.click(button('Проверить обновления'));
	await screen.findByText('Связь с GitHub прервана');
	expect(screen.getByText(enabled.package!.sha256)).toBeVisible();
	expect(input()).toHaveValue('37411');
	expect(save()).toBeEnabled();
});
