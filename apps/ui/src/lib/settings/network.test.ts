import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import Network from './NetworkHarness.test-helper.svelte';

const users = vi.hoisted(() => ({ listRoles: vi.fn() }));
vi.mock('#lib/api/users.js', () => users);
const bridge = vi.hoisted(() => ({
	status: vi.fn(),
	setHost: vi.fn(),
	findWorkshops: vi.fn(),
	inspectWorkshop: vi.fn(),
	forgetWorkshop: vi.fn(),
	useWorkshop: vi.fn(),
	leaveWorkshop: vi.fn()
}));
vi.mock('#lib/platform/network.js', () => bridge);
vi.mock('#lib/platform/tauri.js', () => ({ isTauri: () => true }));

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
