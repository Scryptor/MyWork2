import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { display } from '#lib/design/prefs.svelte.js';
import { isTauri } from '#lib/platform/tauri.js';
import Network from './NetworkHarness.test-helper.svelte';

const users = vi.hoisted(() => ({ listRoles: vi.fn() }));
vi.mock('#lib/api/users.js', () => users);
const bridge = vi.hoisted(() => ({
	status: vi.fn(),
	prepareTransfer: vi.fn(),
	setHost: vi.fn(),
	findWorkshops: vi.fn(),
	inspectWorkshop: vi.fn(),
	forgetWorkshop: vi.fn(),
	useWorkshop: vi.fn(),
	leaveWorkshop: vi.fn()
}));
vi.mock('#lib/platform/network.js', () => bridge);
vi.mock('#lib/platform/tauri.js', () => ({ isTauri: vi.fn(() => true) }));

beforeEach(() => {
	vi.resetAllMocks();
	bridge.status.mockResolvedValue({ mode: 'local' });
});

it('offers to create the first administrator before sharing the database', async () => {
	render(Network, { manage: true, openMode: true });
	users.listRoles.mockResolvedValue([
		{ id: 1, name: 'Мастер', permissions: [] },
		{ id: 2, name: 'Руководитель', permissions: ['settings_manage', 'users_manage'] }
	]);
	await userEvent.click(await screen.findByRole('button', { name: 'Создать администратора' }));
	await screen.findByRole('dialog');
	expect(screen.getByRole('switch', { name: 'Может входить в программу' })).toBeChecked();
	expect(screen.getByRole('combobox')).toHaveTextContent('Руководитель');
	expect(screen.queryByRole('button', { name: 'Включить режим хоста' })).toBeNull();
	expect(bridge.setHost).not.toHaveBeenCalled();
});

it('only remembers the certificate of the selected address after comparing the code', async () => {
	const address = '192.168.10.2:8443';
	bridge.findWorkshops.mockResolvedValue([{ address, name: 'Мастерская' }]);
	bridge.inspectWorkshop.mockResolvedValue({ address, code: 'F10E 9900 A8F0 C102', known: false });
	render(Network);
	await userEvent.click(await screen.findByRole('button', { name: 'Найти в сети' }));
	await userEvent.click(await screen.findByRole('button', { name: /Мастерская/ }));
	await screen.findByText('F10E 9900 A8F0 C102');
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
	await userEvent.click(screen.getByRole('button', { name: 'Код совпадает, подключиться' }));
	await waitFor(() =>
		expect(bridge.useWorkshop).toHaveBeenCalledWith(address, 'F10E 9900 A8F0 C102')
	);
});

it('does not confirm a code after editing the server address', async () => {
	const address = '192.168.10.2:8443';
	bridge.inspectWorkshop.mockResolvedValue({ address, code: 'F10E 9900 A8F0 C102', known: false });
	render(Network);
	const input = await screen.findByRole('textbox', { name: 'Адрес сервера' });
	await userEvent.type(input, address);
	await userEvent.click(screen.getByRole('button', { name: 'Проверить адрес' }));
	await screen.findByText('F10E 9900 A8F0 C102');
	await userEvent.clear(input);
	expect(screen.queryByText('F10E 9900 A8F0 C102')).toBeNull();
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
});

it('shows the address and verification code after the host starts', async () => {
	bridge.setHost.mockResolvedValue({
		mode: 'host',
		port: 8443,
		addresses: ['192.168.10.2:8443'],
		code: 'F10E 9900 A8F0 C102'
	});
	render(Network, { manage: true });
	await userEvent.click(await screen.findByRole('button', { name: 'Включить режим хоста' }));
	expect(await screen.findByText('F10E 9900 A8F0 C102')).toBeVisible();
	expect(screen.getByText('192.168.10.2:8443')).toBeVisible();
	expect(bridge.setHost).toHaveBeenCalledWith(8443);
});

it('requires confirmation to forget the old pin and a fresh comparison before switching', async () => {
	const address = '192.168.10.2:8443';
	const old = 'AAAA AAAA AAAA AAAA';
	const fresh = 'BBBB BBBB BBBB BBBB';
	bridge.inspectWorkshop
		.mockResolvedValueOnce({ address, code: old, known: false, changed: true })
		.mockResolvedValueOnce({ address, code: fresh, known: false, changed: false });
	render(Network);
	await userEvent.type(await screen.findByRole('textbox', { name: 'Адрес сервера' }), address);
	await userEvent.click(screen.getByRole('button', { name: 'Проверить адрес' }));
	expect(await screen.findByRole('alert')).toHaveTextContent('Сертификат мастерской изменился');
	expect(screen.queryByRole('button', { name: 'Код совпадает, подключиться' })).toBeNull();
	const forgot = () => screen.getByRole('button', { name: 'Забыть старый сертификат' });
	// При закрытии диалога блокировка указателя может сниматься позже самого окна.
	const closed = () =>
		waitFor(() => {
			expect(screen.queryByRole('alertdialog')).toBeNull();
			expect(getComputedStyle(document.body).pointerEvents).not.toBe('none');
		});
	await userEvent.click(forgot());
	expect(await screen.findByRole('alertdialog')).toHaveTextContent(address);
	await userEvent.click(screen.getByRole('button', { name: 'Отмена' }));
	await closed();
	expect(bridge.forgetWorkshop).not.toHaveBeenCalled();
	await userEvent.click(forgot());
	await userEvent.click(await screen.findByRole('button', { name: 'Забыть сертификат' }));
	await waitFor(() => expect(bridge.forgetWorkshop).toHaveBeenCalledWith(address, old));
	await closed();
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
	expect(bridge.inspectWorkshop).toHaveBeenCalledTimes(1);
	await userEvent.click(await screen.findByRole('button', { name: 'Проверить адрес' }));
	await screen.findByText(fresh);
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
	await userEvent.click(screen.getByRole('button', { name: 'Код совпадает, подключиться' }));
	await waitFor(() => expect(bridge.useWorkshop).toHaveBeenCalledWith(address, fresh));
});

it('prepares the local workshop and requires checking the result before connecting', async () => {
	bridge.prepareTransfer.mockResolvedValue([
		'/copy/mywork-transfer',
		{ orders: 14, clients: 9, files: 3 }
	]);
	render(Network, { manage: true, settings: true });
	await userEvent.click(
		await screen.findByRole('button', { name: 'Перейти на выделенный сервер' })
	);
	await userEvent.click(screen.getByRole('button', { name: 'Подготовить копию' }));
	expect(await screen.findByText('/copy/mywork-transfer')).toBeVisible();
	expect(screen.getByText(/Заказы — 14/)).toBeVisible();
	expect(screen.getByText(/Клиенты — 9/)).toBeVisible();
	expect(screen.getByText(/Файлы — 3/)).toBeVisible();
	expect(screen.getByRole('button', { name: 'Перейти к подключению' })).toBeDisabled();
	await userEvent.click(screen.getByRole('checkbox', { name: /сверены/ }));
	await userEvent.click(screen.getByRole('button', { name: 'Перейти к подключению' }));
	expect(await screen.findByRole('textbox', { name: 'Адрес сервера' })).toHaveFocus();
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
});

it('does not offer a database copy outside the local administrator settings', async () => {
	render(Network, { manage: false, settings: true });
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Перейти на выделенный сервер' })).toBeNull();
});

it('вошедший сотрудник может подключить свой телефон, до нажатия QR не создаётся', async () => {
	bridge.status.mockResolvedValue({
		mode: 'host',
		port: 8443,
		addresses: ['192.168.10.2:8443'],
		code: 'ABCD',
		discoverable: true
	});
	render(Network, { settings: true, manage: false });
	expect(await screen.findByRole('button', { name: 'Подключить телефон' })).toBeVisible();
	expect(screen.queryByRole('dialog')).toBeNull();
});

it('в режиме без пароля персональный QR недоступен', async () => {
	render(Network, { settings: true, manage: true, openMode: true });
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
});

it('на телефоне вместо QR предлагает добавить MyWork на главный экран', async () => {
	const mobile = vi.spyOn(display, 'phone', 'get').mockReturnValue(true);
	vi.mocked(isTauri).mockReturnValue(false);
	try {
		render(Network, { settings: true });
		expect(await screen.findByText(/Добавить на главный экран/)).toBeVisible();
		expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	} finally {
		mobile.mockRestore();
	}
});

it('отключает сохранённый режим хоста, даже если его запуск не удался', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', problem: 'Порт занят' });
	bridge.setHost.mockResolvedValue({ mode: 'local', problem: null });
	render(Network, { settings: true, manage: true });
	await screen.findByText('Порт занят');
	await userEvent.click(screen.getByRole('button', { name: 'Отключить режим хоста' }));
	expect(bridge.setHost).toHaveBeenCalledWith(null);
	await waitFor(() => expect(screen.queryByText('Порт занят')).toBeNull());
});

it('не даёт отключить не запустившийся хост без права управления', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', problem: 'Порт занят' });
	render(Network, { settings: true, manage: false });
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Отключить режим хоста' })).toBeNull();
});
