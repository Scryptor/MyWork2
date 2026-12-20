import { mockIPC } from '@tauri-apps/api/mocks';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { supportReport } from '#lib/support/journal.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { display } from '#lib/design/prefs.svelte.js';
import * as transport from '#lib/mobile/transport.js';
import { isTauri } from '#lib/platform/tauri.js';
import Network from './NetworkHarness.test-helper.svelte';

const users = vi.hoisted(() => ({ listRoles: vi.fn() }));
vi.mock('#lib/api/users.js', () => users);
const bridge = vi.hoisted(() => ({
	status: vi.fn(),
	checkNetworkPorts: vi.fn(),
	startDesktopPairing: vi.fn(),
	cancelDesktopPairing: vi.fn(),
	desktopPairingActive: vi.fn(),
	prepareTransfer: vi.fn(),
	setHost: vi.fn(),
	setLanHttp: vi.fn(),
	setPhoneHttps: vi.fn(),
	exportPhoneCa: vi.fn(),
	pickPhonePem: vi.fn(),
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
	bridge.checkNetworkPorts.mockImplementation(async ({ host, phone }) => ({
		host,
		phone: phone?.port ?? null
	}));
	bridge.desktopPairingActive.mockResolvedValue(true);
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
	await userEvent.click(
		await screen.findByRole('button', { name: 'Подключиться по длинному коду' })
	);
	await screen.findByText('F10E 9900 A8F0 C102');
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
	await userEvent.click(screen.getByRole('button', { name: 'Код совпадает, подключиться' }));
	await waitFor(() =>
		expect(bridge.useWorkshop).toHaveBeenCalledWith(address, 'F10E 9900 A8F0 C102', {
			manual: true
		})
	);
});

it('does not confirm a code after editing the server address', async () => {
	const address = '192.168.10.2:8443';
	bridge.inspectWorkshop.mockResolvedValue({ address, code: 'F10E 9900 A8F0 C102', known: false });
	render(Network);
	await choose('Вставить ссылку или IP-адрес');
	const input = await screen.findByRole('textbox', { name: 'Адрес сервера' });
	await userEvent.type(input, address);
	await userEvent.click(screen.getByRole('button', { name: 'Проверить адрес' }));
	await userEvent.click(
		await screen.findByRole('button', { name: 'Подключиться по длинному коду' })
	);
	await screen.findByText('F10E 9900 A8F0 C102');
	await choose('Назад');
	await userEvent.clear(screen.getByRole('textbox', { name: 'Адрес сервера' }));
	expect(screen.queryByText('F10E 9900 A8F0 C102')).toBeNull();
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
});

it('shows the address and verification code after the host starts', async () => {
	bridge.setHost.mockResolvedValue({
		mode: 'host',
		port: 8443,
		addresses: ['192.168.10.2:8443', '192.168.10.2:8443'],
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
	await choose('Вставить ссылку или IP-адрес');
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
	expect(screen.getByRole('alertdialog')).toHaveTextContent('Код прежнего сертификата ' + old);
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
	await userEvent.click(
		await screen.findByRole('button', { name: 'Подключиться по длинному коду' })
	);
	await screen.findByText(fresh);
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
	await userEvent.click(screen.getByRole('button', { name: 'Код совпадает, подключиться' }));
	await waitFor(() =>
		expect(bridge.useWorkshop).toHaveBeenCalledWith(address, fresh, { manual: true })
	);
});

it('prepares the local workshop and requires checking the result before connecting', async () => {
	bridge.prepareTransfer.mockResolvedValue([
		'/copy/mywork-transfer',
		{ orders: 14, clients: 9, files: 3 }
	]);
	render(Network, { manage: true, settings: true });
	await choose('Свой сервер (VPS)');
	await userEvent.click(await screen.findByRole('button', { name: 'Перенести вручную' }));
	await userEvent.click(screen.getByRole('button', { name: 'Подготовить копию' }));
	expect(await screen.findByText('/copy/mywork-transfer')).toBeVisible();
	expect(screen.queryByRole('checkbox', { name: /сверены/ })).toBeNull();
	await choose('Далее');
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
	await choose('Этот компьютер');
	await choose('Вставить ссылку или IP-адрес');
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Перенести вручную' })).toBeNull();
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
	await choose('Телефон');
	expect(screen.getByText(/администратор.*без установки сертификата/i)).toBeVisible();
	expect(await screen.findByRole('button', { name: 'Подключить телефон' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Включить HTTP' })).toBeNull();
	expect(screen.queryByRole('dialog')).toBeNull();
});

async function choose(name: string) {
	await userEvent.click(await screen.findByRole('button', { name }));
}

async function reviewPhone(method = 'Без установки сертификата') {
	await choose('Войти на телефоне');
	await choose(method);
	await choose('Далее');
}

const host = {
	mode: 'host',
	port: 8443,
	addresses: ['192.168.10.2:8443'],
	code: 'ABCD',
	discoverable: true
};

const phone = {
	ip: '192.168.10.2',
	hostname: '192.168.10.2',
	port: 9443,
	fingerprint: 'AB'.repeat(32)
};

it('отделяет выбор способа от IP и согласия, сбрасывает согласие при возврате', async () => {
	bridge.status.mockResolvedValue({ ...host, addresses: [...host.addresses, '10.0.0.3:8443'] });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	await choose('Войти на телефоне');
	expect(screen.getByRole('button', { name: 'С шифрованием' })).toBeVisible();
	expect(screen.queryByRole('radio')).toBeNull();
	expect(screen.queryByRole('button', { name: 'Параметры подключения' })).toBeNull();
	await choose('Без установки сертификата');
	expect(screen.getByText(/IP-адрес — номер этого компьютера/)).toBeVisible();
	expect(screen.queryByRole('checkbox')).toBeNull();
	await userEvent.click(screen.getByRole('radio', { name: phone.ip }));
	await choose('Далее');
	expect(screen.getByText(phone.ip)).toBeVisible();
	const consent = () => screen.getByRole('checkbox', { name: /Разрешить вход/ });
	await userEvent.click(consent());
	await choose('Назад');
	expect(screen.getByRole('radio', { name: phone.ip })).toBeChecked();
	await choose('Далее');
	expect(consent()).not.toBeChecked();
	await choose('Назад');
	await choose('Назад');
	await choose('Назад');
	expect(screen.getByRole('button', { name: 'Только отправлять фото' })).toBeVisible();
	expect(bridge.checkNetworkPorts).not.toHaveBeenCalled();
});

it('обновляет список IP после подключения компьютера к сети', async () => {
	bridge.status
		.mockResolvedValueOnce({ mode: 'local', addresses: [] })
		.mockResolvedValue({ mode: 'local', addresses: host.addresses });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await choose('Войти на телефоне');
	await choose('С шифрованием');
	expect(screen.queryByRole('button', { name: 'Включить режим хоста' })).toBeNull();
	await choose('Обновить список');
	expect(await screen.findByText(phone.ip)).toBeVisible();
	await choose('Далее');
	expect(screen.getByRole('button', { name: 'Включить режим хоста' })).toBeEnabled();
});

it.each([
	['Без сертификата', { http: { ip: phone.ip, port: 80, photos_only: true } }],
	['Создать сертификат', { phone: { ip: phone.ip, port: 9443 } }]
])('запускает хост и телефон одной командой в режиме «%s»', async (label, config) => {
	bridge.status.mockResolvedValue({ mode: 'local', addresses: host.addresses });
	bridge.setHost.mockResolvedValue(host);
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	if ('http' in config) {
		await choose('Только отправлять фото');
		await choose('Далее');
	} else await reviewPhone('С шифрованием');
	await userEvent.click(screen.getByRole('button', { name: 'Включить режим хоста' }));
	expect(bridge.setHost).toHaveBeenCalledWith(8443, config);
	expect(bridge.setLanHttp).not.toHaveBeenCalled();
	expect(bridge.setPhoneHttps).not.toHaveBeenCalled();
});

it('для своего сертификата требует два файла и показывает в адресе имя сервера без экспорта ключа', async () => {
	const custom = {
		hostname: 'shop.example',
		chain: '/folder/fullchain.pem',
		key: '/folder/privkey.pem'
	};
	bridge.status.mockResolvedValue({ mode: 'local', addresses: host.addresses });
	bridge.pickPhonePem.mockResolvedValueOnce(custom.chain).mockResolvedValueOnce(custom.key);
	bridge.setHost.mockResolvedValue({
		...host,
		phone: { ...phone, hostname: custom.hostname, fingerprint: null }
	});
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await choose('Войти на телефоне');
	await choose('У меня есть сертификат и ключ');
	await choose('Свой сертификат');
	await choose('Далее');
	const start = screen.getByRole('button', { name: 'Включить режим хоста' });
	expect(start).toBeDisabled();
	expect(screen.getByText(/ключ без пароля в формате PEM/)).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: 'Выбрать сертификат' }));
	expect(start).toBeDisabled();
	await userEvent.click(screen.getByRole('button', { name: 'Выбрать ключ' }));
	await userEvent.type(
		screen.getByRole('textbox', { name: 'Имя сервера для телефона' }),
		custom.hostname
	);
	await userEvent.click(start);
	expect(bridge.setHost).toHaveBeenCalledWith(8443, {
		phone: { ip: phone.ip, port: 9443, custom }
	});
	expect(await screen.findByText('https://shop.example:9443')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Сохранить сертификат' })).toBeNull();
	expect(screen.queryByText(/privkey/)).toBeNull();
});

it('включает HTTPS только для телефона, показывает инструкцию и сохраняет сертификат по запросу', async () => {
	bridge.status.mockResolvedValue(host);
	bridge.setPhoneHttps.mockResolvedValueOnce({ ...host, phone }).mockResolvedValue(host);
	bridge.exportPhoneCa.mockResolvedValueOnce('MyWork-ABABABABABAB.cer').mockResolvedValue(null);
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await reviewPhone('С шифрованием');
	await choose('Параметры подключения');
	expect(screen.getByRole('textbox', { name: 'Порт HTTPS для телефона' })).toHaveValue('9443');
	expect(screen.queryByRole('button', { name: 'Включить HTTP' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Сохранить сертификат' })).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Включить HTTPS' }));
	expect(await screen.findByText('https://192.168.10.2:9443')).toBeVisible();
	expect(bridge.setPhoneHttps).toHaveBeenCalledWith({ ip: phone.ip, port: phone.port });
	expect(screen.getByText(phone.fingerprint)).toBeVisible();
	expect(screen.queryByText('192.168.10.2:8443')).toBeNull();
	expect(screen.queryByRole('radio', { name: 'Без сертификата' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	expect(screen.getByText('Шаг 3 из 5')).toBeVisible();
	expect(screen.queryByText(/Сертификат ЦС/)).toBeNull();
	expect(bridge.exportPhoneCa).not.toHaveBeenCalled();
	const save = screen.getByRole('button', { name: 'Сохранить сертификат' });
	await userEvent.click(save);
	expect(await screen.findByText(/MyWork-ABABABABABAB.cer/)).toBeVisible();
	await userEvent.click(save);
	expect(screen.queryByText(/MyWork-ABABABABABAB.cer/)).toBeNull();
	await choose('iPhone');
	expect(screen.getByText(/Настройки доверия сертификатов/)).toBeVisible();
	expect(screen.queryByText(/Сертификат ЦС/)).toBeNull();
	expect(screen.getByText('Шаг 4 из 5')).toBeVisible();
	await choose('Назад');
	await choose('Android');
	expect(screen.getByText(/Сертификат ЦС/)).toBeVisible();
	await choose('Сертификат установлен');
	expect(screen.getByRole('button', { name: 'Подключить телефон' })).toBeVisible();
	await choose('Управление доступом');
	await choose('Отключить HTTPS');
	expect(bridge.setPhoneHttps).toHaveBeenLastCalledWith(null);
	expect(screen.queryByText(phone.fingerprint)).toBeNull();
	expect(bridge.setHost).not.toHaveBeenCalled();
	expect(bridge.setLanHttp).not.toHaveBeenCalled();
});

it('показывает сотруднику инструкцию, экспорт и управление HTTPS доступны администратору', async () => {
	bridge.status.mockResolvedValue({ ...host, phone });
	render(Network, { settings: true });
	await choose('Телефон');
	await choose('Как установить сертификат');
	expect(await screen.findByText(phone.fingerprint)).toBeVisible();
	expect(screen.getByRole('button', { name: 'iPhone' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Сохранить сертификат' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Отключить HTTPS' })).toBeNull();
});

it('даёт повторить запуск HTTPS с другим портом после ошибки и не включает HTTP', async () => {
	bridge.status.mockResolvedValue({ ...host, phone_problem: 'Порт занят' });
	bridge.setPhoneHttps.mockResolvedValue({ ...host, phone: { ...phone, port: 9444 } });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	expect(await screen.findByText('Порт занят')).toBeVisible();
	await choose('С шифрованием');
	await choose('Далее');
	await choose('Параметры подключения');
	expect(screen.queryByRole('button', { name: 'Включить HTTP' })).toBeNull();
	const port = screen.getByRole('textbox', { name: 'Порт HTTPS для телефона' });
	await userEvent.clear(port);
	await userEvent.type(port, '9444');
	await userEvent.click(screen.getByRole('button', { name: 'Включить HTTPS' }));
	expect(bridge.setPhoneHttps).toHaveBeenCalledWith({ ip: phone.ip, port: 9444 });
	expect(await screen.findByText('https://192.168.10.2:9444')).toBeVisible();
	expect(screen.queryByText('Порт занят')).toBeNull();
});

it('можно отключить не запустившийся HTTPS, даже если сеть недоступна', async () => {
	bridge.status.mockResolvedValue({
		...host,
		addresses: [],
		phone_problem: 'Прежний адрес недоступен'
	});
	bridge.setPhoneHttps.mockResolvedValue({ ...host, addresses: [] });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await userEvent.click(await screen.findByRole('button', { name: 'Отключить HTTPS' }));
	expect(bridge.setPhoneHttps).toHaveBeenCalledWith(null);
	expect(screen.queryByText('Прежний адрес недоступен')).toBeNull();
});

it('администратор явно разрешает только съёмку до отключения HTTP', async () => {
	bridge.status.mockResolvedValue(host);
	const http = { ip: '192.168.10.2', port: 80, photos_only: true };
	bridge.setLanHttp.mockResolvedValueOnce({ ...host, http }).mockResolvedValue(host);
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await choose('Только отправлять фото');
	await choose('Далее');
	await choose('Параметры подключения');
	const enable = await screen.findByRole('button', { name: 'Включить HTTP' });
	expect(screen.getByRole('textbox', { name: 'Порт HTTP' })).toHaveValue('80');
	expect(screen.queryByRole('checkbox', { name: 'Разрешить вход в MyWork по HTTP' })).toBeNull();
	expect(screen.getByText(/перехватить фотографии/)).toBeVisible();
	expect(bridge.setLanHttp).not.toHaveBeenCalled();
	await userEvent.click(enable);
	expect(await screen.findByText('http://192.168.10.2')).toBeVisible();
	expect(bridge.setLanHttp).toHaveBeenCalledWith(http);
	expect(screen.getByText(/Только съёмка/)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	await choose('Управление доступом');
	await choose('Отключить HTTP');
	expect(await screen.findByRole('button', { name: 'Войти на телефоне' })).toBeVisible();
	expect(bridge.setLanHttp).toHaveBeenLastCalledWith(null);
	expect(screen.queryByText('http://192.168.10.2')).toBeNull();
	expect(screen.queryByText('192.168.10.2:8443')).toBeNull();
	expect(bridge.setHost).not.toHaveBeenCalled();
});

it('среди нескольких адресов выбирают сеть вручную и отдельно разрешают вход', async () => {
	const network = { ...host, addresses: [...host.addresses, '169.254.1.2:8443', '10.0.0.3:8443'] };
	bridge.status.mockResolvedValue(network);
	const http = { ip: '10.0.0.3', port: 88, photos_only: false };
	bridge.setLanHttp.mockResolvedValue({ ...network, http });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await choose('Войти на телефоне');
	await choose('Без установки сертификата');
	expect(screen.getByRole('button', { name: 'Далее' })).toBeDisabled();
	expect(screen.getAllByRole('radio')).toHaveLength(2);
	await userEvent.click(screen.getByRole('radio', { name: '10.0.0.3' }));
	await choose('Далее');
	await choose('Параметры подключения');
	const enable = await screen.findByRole('button', { name: 'Включить HTTP' });
	expect(enable).toBeDisabled();
	const port = screen.getByRole('textbox', { name: 'Порт HTTP' });
	await userEvent.clear(port);
	await userEvent.type(port, '88');
	await userEvent.click(screen.getByRole('checkbox', { name: 'Разрешить вход в MyWork по HTTP' }));
	expect(screen.getByText(/пароли.*данные клиентов/)).toBeVisible();
	await userEvent.click(enable);
	expect(await screen.findByText('http://10.0.0.3:88')).toBeVisible();
	expect(bridge.setLanHttp).toHaveBeenCalledWith(http);
});

it('недоступный порт HTTP не мешает работающему хосту и позволяет повторить настройку', async () => {
	bridge.status.mockResolvedValue(host);
	bridge.setLanHttp.mockRejectedValue(new Error('Порт занят'));
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await reviewPhone();
	await choose('Параметры подключения');
	await userEvent.click(screen.getByRole('checkbox', { name: /Разрешить вход/ }));
	const enable = await screen.findByRole('button', { name: 'Включить HTTP' });
	const port = screen.getByRole('textbox', { name: 'Порт HTTP' });
	for (const bad of ['0', '65536', '8443']) {
		await userEvent.clear(port);
		await userEvent.type(port, bad);
		await userEvent.click(enable);
		expect(screen.getByRole('alert')).toBeVisible();
		expect(bridge.setLanHttp).not.toHaveBeenCalled();
	}
	await userEvent.clear(port);
	await userEvent.type(port, '8080');
	await userEvent.click(enable);
	const form = screen.getByRole('group', { name: 'Телефон в локальной сети' });
	expect(await within(form).findByText('Порт занят')).toBeVisible();
	expect(screen.queryByText('192.168.10.2:8443')).toBeNull();
	expect(enable).toBeEnabled();
	expect(screen.queryByRole('button', { name: 'Отключить HTTP' })).toBeNull();
});

it('после смены сети не предлагает неактуальный адрес и разрешает отключить HTTP', async () => {
	bridge.status.mockResolvedValue({
		...host,
		http: { ip: '192.168.10.3', port: 80, photos_only: false }
	});
	bridge.setLanHttp.mockResolvedValue(host);
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	const stop = await screen.findByRole('button', { name: 'Отключить HTTP' });
	expect(screen.getByText(/Адрес HTTP больше недоступен/)).toBeVisible();
	expect(screen.queryByText('http://192.168.10.3')).toBeNull();
	await userEvent.click(stop);
	await reviewPhone();
	expect(
		screen.getByRole('checkbox', { name: 'Разрешить вход в MyWork по HTTP' })
	).not.toBeChecked();
});

it('в режиме без пароля персональный QR недоступен', async () => {
	render(Network, { settings: true, manage: true, openMode: true });
	await choose('Телефон');
	expect(screen.getByRole('heading', { name: 'Телефон' })).toBeVisible();
	expect(screen.getByRole('button', { name: 'Создать администратора' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	await choose('К выбору задачи');
	await choose('Этот компьютер');
	await choose('Вставить ссылку или IP-адрес');
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
});

it('показывает занятый порт хоста в журнале сети без ошибки настройки телефона', async () => {
	resetSession();
	bridge.checkNetworkPorts.mockRejectedValue(new Error('Укажите другой порт'));
	render(Network, { settings: true, manage: true });
	await choose('Другой компьютер');
	await choose('Включить режим хоста');
	expect(await screen.findByText('Укажите другой порт')).toBeVisible();
	expect(supportReport('phone').text).toContain('Нет событий');
	expect(supportReport('network').text).toContain('Не удалось выполнить настройку сети');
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

it('в браузере телефона по HTTP сообщает об ограничениях и не обещает установку', () => {
	const mobile = vi.spyOn(display, 'phone', 'get').mockReturnValue(true);
	const http = vi.spyOn(transport, 'plainNetwork').mockReturnValue(true);
	vi.mocked(isTauri).mockReturnValue(false);
	try {
		render(Network, { settings: true });
		expect(screen.getByText(/без шифрования/)).toBeVisible();
		expect(screen.queryByText(/главный экран/)).toBeNull();
		expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	} finally {
		mobile.mockRestore();
		http.mockRestore();
	}
});

it('отключает сохранённый режим хоста, даже если его запуск не удался', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', problem: 'Порт занят' });
	bridge.setHost.mockResolvedValue({ mode: 'local', problem: null });
	render(Network, { settings: true, manage: true });
	await choose('Другой компьютер');
	await screen.findByText('Порт занят');
	await userEvent.click(screen.getByRole('button', { name: 'Отключить режим хоста' }));
	expect(bridge.setHost).toHaveBeenCalledWith(null);
	await waitFor(() => expect(screen.queryByText('Порт занят')).toBeNull());
});

it('не даёт отключить не запустившийся хост без права управления', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', problem: 'Порт занят' });
	render(Network, { settings: true, manage: false });
	await choose('Этот компьютер');
	await choose('Вставить ссылку или IP-адрес');
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Отключить режим хоста' })).toBeNull();
});

it.each([true, false])(
	'возвращает сохранённый маршрут на VPS в настройках и до входа, настройки %s',
	async (settings) => {
		const ipc = vi.fn().mockResolvedValue(null);
		mockIPC(ipc);
		try {
			bridge.status.mockResolvedValue({ mode: 'local', saved_vps: '203.0.113.44' });
			render(Network, { settings });
			const action = await screen.findByRole('button', { name: 'Вернуться к мастерской на VPS' });
			expect(action).toHaveAccessibleDescription(/203\.0\.113\.44/);
			await userEvent.click(action);
			await waitFor(() => expect(ipc.mock.calls.map(([name]) => name)).toContain('vps_reopen'));
		} finally {
			leaveDesktop();
		}
	}
);

it('не предлагает возврат без сохранённого маршрута', async () => {
	render(Network);
	await screen.findByRole('button', { name: 'Найти в сети' });
	expect(screen.queryByRole('button', { name: 'Вернуться к мастерской на VPS' })).toBeNull();
});

it('требует подтвердить замену сохранённого доступа перед переносом', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', saved_vps: '203.0.113.44' });
	render(Network, { manage: true, settings: true });
	await choose('Свой сервер (VPS)');
	await choose('Перенести на свой сервер');
	expect(await screen.findByRole('alertdialog')).toHaveTextContent('203.0.113.44');
	expect(screen.queryByLabelText('IP сервера')).toBeNull();
	await choose('Отмена');
	await waitFor(() => {
		expect(screen.queryByRole('alertdialog')).toBeNull();
		expect(getComputedStyle(document.body).pointerEvents).not.toBe('none');
	});
	expect(screen.queryByLabelText('IP сервера')).toBeNull();
	await choose('Перенести на свой сервер');
	await choose('Продолжить');
	expect(await screen.findByLabelText('IP сервера')).toBeVisible();
});

it.each(['host', 'local'])(
	'в %s администратор открывает перенос текущей мастерской без выбора файлов',
	async (mode) => {
		bridge.status.mockResolvedValue(mode === 'host' ? host : { mode: 'local' });
		render(Network, { manage: true, settings: true });
		await choose('Свой сервер (VPS)');
		const placement = await screen.findByRole('region', { name: 'Мастерская на своём сервере' });
		expect(!!within(placement).queryByRole('button', { name: 'Перенести вручную' })).toBe(
			mode === 'local'
		);
		await userEvent.click(
			within(placement).getByRole('button', { name: 'Перенести на свой сервер' })
		);
		expect(screen.getByLabelText('IP сервера')).toBeVisible();
		expect(screen.getByRole('button', { name: 'Далее' })).toBeDisabled();
		expect(bridge.prepareTransfer).not.toHaveBeenCalled();
		await userEvent.click(screen.getByRole('button', { name: 'Отмена' }));
		expect(await screen.findByRole('button', { name: 'Перенести на свой сервер' })).toBeVisible();
	}
);

it.each([
	{ manage: true, settings: false },
	{ manage: false, settings: true },
	{ manage: true, settings: true, openMode: true }
])('не предлагает перенос без прав, до входа и в открытом режиме %s', async (props) => {
	render(Network, props);
	if (props.settings) await choose('Этот компьютер');
	await choose('Вставить ссылку или IP-адрес');
	await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.queryByRole('button', { name: 'Перенести на свой сервер' })).toBeNull();
});

it('в браузере не печатает форму SSH и не обращается к Tauri', () => {
	vi.mocked(isTauri).mockReturnValue(false);
	render(Network, { manage: true, settings: true });
	expect(screen.queryByRole('button', { name: 'Перенести на свой сервер' })).toBeNull();
	expect(bridge.status).not.toHaveBeenCalled();
});

it('передаёт приглашение в проверку, в форме после проверки оставляет адрес', async () => {
	const candidate = { address: '203.0.113.44:8443', known: true, code: 'ABCD' };
	bridge.inspectWorkshop.mockResolvedValue(candidate);
	render(Network, { settings: true });
	await choose('Этот компьютер');
	await choose('Вставить ссылку или IP-адрес');
	const input = await screen.findByRole('textbox', { name: 'Адрес сервера' });
	expect(screen.getByText(/вставьте приглашение/i)).toBeVisible();
	await userEvent.type(input, 'MW1.test');
	await userEvent.click(screen.getByRole('button', { name: 'Проверить адрес' }));
	expect(await screen.findByText(candidate.address)).toBeVisible();
	expect(bridge.inspectWorkshop).toHaveBeenCalledWith('MW1.test');
	await userEvent.click(screen.getByRole('button', { name: 'Подключиться' }));
	expect(bridge.useWorkshop).toHaveBeenCalledWith(candidate.address, candidate.code);
});

it('в закрытом режиме VPS не предлагает QR и исключает возврат в устаревшую локальную базу', async () => {
	bridge.status.mockResolvedValue({
		mode: 'client',
		address: '203.0.113.44',
		code: '',
		vps_archived: true,
		vps_private: true
	});
	render(Network, { settings: true, manage: true });
	expect(await screen.findByText(/исходная копия/i)).toBeVisible();
	expect(screen.queryByRole('textbox', { name: 'Адрес сервера' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Вернуться к локальной базе' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Перенести на свой сервер' })).toBeNull();
});

it.each([true, false])(
	'владелец видит код один раз, переход в другую мастерскую зависит от архива %s',
	async (archived) => {
		const network = {
			mode: 'client',
			address: '203.0.113.44:8443',
			code: 'ABCD',
			vps_archived: archived
		};
		bridge.status.mockResolvedValue(network);
		setToken('test-session', false, 1);
		mockIPC(() => ({
			...network,
			actions: ['diagnose'],
			workstation: 'ok',
			inspection: {
				version: 1,
				proxy: 'container',
				docker: 'compatible',
				http_port: 8080,
				https_port: 8443,
				services: [],
				addresses: [],
				checked_at: 1700000000
			},
			https: {
				status: 'confirmed',
				proxy: 'container',
				local: 'ok',
				ip: '203.0.113.44',
				https_port: 8443
			},
			ip: '203.0.113.44',
			operation_id: 'test',
			stage: 'ready',
			remembered: true,
			published: true
		}));
		try {
			render(Network, { settings: true, manage: true });
			await choose('Мой сервер');
			expect(await screen.findByText('Мой сервер')).toBeVisible();
			expect(screen.getAllByText('ABCD')).toHaveLength(1);
			expect(screen.queryByRole('button', { name: 'Подключить телефон' })).toBeNull();
			expect(screen.queryByRole('textbox', { name: 'Адрес сервера' })).toBeNull();
			const switchButton = screen.queryByRole('button', {
				name: 'Подключиться к другой мастерской'
			});
			if (archived) expect(switchButton).toBeNull();
			else {
				await userEvent.click(switchButton!);
				await choose('Вставить ссылку или IP-адрес');
				expect(screen.getByRole('textbox', { name: 'Адрес сервера' })).toBeVisible();
			}
			expect(screen.queryByRole('button', { name: 'Вернуться к локальной базе' })).toBeNull();
			await userEvent.click(screen.getByRole('button', { name: 'Управление сервером' }));
			if (archived) expect(screen.getByText(/исходная копия/i)).toBeVisible();
		} finally {
			clearToken();
			leaveDesktop();
		}
	}
);

it('в мастере сначала предлагает задачи, без запуска соединений и генерации кодов', async () => {
	render(Network, { manage: true, settings: true });
	await screen.findByText('Что хотите подключить?');
	for (const name of [
		'Телефон',
		'Другой компьютер',
		'Этот компьютер',
		'Свой сервер (VPS)',
		'Помощь и журнал'
	]) {
		expect(screen.getByRole('button', { name })).toBeVisible();
	}
	expect(screen.queryByRole('textbox')).toBeNull();
	await choose('Телефон');
	await choose('Войти на телефоне');
	await choose('К выбору задачи');
	await choose('Другой компьютер');
	expect(bridge.setHost).not.toHaveBeenCalled();
	expect(bridge.startDesktopPairing).not.toHaveBeenCalled();
	expect(screen.queryByRole('radio', { name: 'Без сертификата' })).toBeNull();
});

it('после публикации VPS обновляет приглашение и позволяет открыть телефон без перезапуска', async () => {
	let published = false;
	const pending = Promise.withResolvers<void>();
	bridge.status.mockImplementation(async () => ({
		mode: 'client',
		address: '203.0.113.44:8443',
		vps_private: !published,
		vps_owner: true,
		code: 'ABCD'
	}));
	setToken('test-session', false, 1);
	mockIPC(async (name) => {
		if (name === 'vps_https') {
			await pending.promise;
			published = true;
		}
		return {
			ip: '203.0.113.44',
			operation_id: 'test',
			stage: 'ready',
			remembered: true,
			published,
			actions: ['diagnose'],
			workstation: published ? 'ok' : 'unchecked',
			address: published ? '203.0.113.44:8443' : null,
			inspection: {
				version: 1,
				proxy: 'container',
				docker: 'compatible',
				http_port: 8080,
				https_port: 8443,
				services: [],
				addresses: [],
				checked_at: 1700000000
			},
			https: {
				status: 'confirmed',
				proxy: 'container',
				local: 'ok',
				ip: '203.0.113.44',
				https_port: 8443
			},
			invitation: published ? 'MW1.test' : null
		};
	});
	try {
		render(Network, { manage: true, settings: true });
		await choose('Мой сервер');
		await choose('Проверить ещё раз');
		expect(screen.getByRole('button', { name: 'К выбору задачи' })).toBeDisabled();
		pending.resolve();
		await screen.findByRole('button', { name: 'Скопировать приглашение' });
		await choose('К выбору задачи');
		expect(await screen.findByRole('button', { name: 'Телефон' })).toBeVisible();
		await choose('Мой сервер');
		expect(await screen.findByRole('button', { name: 'Скопировать приглашение' })).toBeVisible();
	} finally {
		pending.resolve();
		clearToken();
		leaveDesktop();
	}
});

it('включает хост на предложенном порту только после согласия, копирует только ссылку и отзывает код при выходе', async () => {
	userEvent.setup();
	const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined);
	bridge.checkNetworkPorts.mockResolvedValueOnce({ host: 8444, phone: null });
	bridge.setHost.mockResolvedValue({ ...host, port: 8444, addresses: ['192.168.10.2:8444'] });
	bridge.startDesktopPairing.mockResolvedValue({ id: 'ticket', pin: '007456', ttl_seconds: 90 });
	try {
		render(Network, { manage: true, settings: true });
		await choose('Другой компьютер');
		await choose('Включить режим хоста');
		expect(bridge.setHost).not.toHaveBeenCalled();
		expect(screen.getByText(/8443.*8444/)).toBeVisible();
		await choose('Использовать предложенные порты');
		await waitFor(() => expect(bridge.setHost).toHaveBeenCalledWith(8444));
		await choose('Далее');
		await choose('Скопировать ссылку');
		expect(writeText).toHaveBeenCalledWith('https://192.168.10.2:8444');
		await choose('Показать код');
		expect(await screen.findByText('007–456')).toBeVisible();
		await choose('К выбору задачи');
		await waitFor(() => expect(bridge.cancelDesktopPairing).toHaveBeenCalledWith('ticket'));
	} finally {
		writeText.mockRestore();
	}
});

it('проверяет оба порта для телефона и не применяет устаревшее предложение', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', addresses: host.addresses });
	bridge.checkNetworkPorts.mockResolvedValueOnce({ host: 8444, phone: 9444 });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await reviewPhone('С шифрованием');
	await choose('Включить режим хоста');
	expect(bridge.checkNetworkPorts).toHaveBeenCalledWith({
		host: 8443,
		phone: { ip: phone.ip, port: 9443, secure: true }
	});
	expect(bridge.setHost).not.toHaveBeenCalled();
	expect(screen.getByText(/9443.*9444/)).toBeVisible();
	expect(screen.getByRole('heading', { name: 'Выбрать другой порт?' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Параметры подключения' })).toBeNull();
	await choose('Назад');
	expect(screen.getByRole('button', { name: 'Параметры подключения' })).toBeVisible();
	await choose('Назад');
	await choose('Назад');
	await choose('Без установки сертификата');
	await choose('Далее');
	expect(screen.queryByRole('button', { name: 'Использовать предложенные порты' })).toBeNull();
});

it('только для снимков явно предлагает временный режим и не разрешает вход', async () => {
	bridge.status.mockResolvedValue({ mode: 'local', addresses: host.addresses });
	bridge.setHost.mockResolvedValue({
		...host,
		http: { ip: phone.ip, port: 8080, photos_only: true }
	});
	bridge.checkNetworkPorts.mockResolvedValueOnce({ host: 8443, phone: 8080 });
	render(Network, { settings: true, manage: true });
	await choose('Телефон');
	await choose('Только отправлять фото');
	await choose('Далее');
	expect(screen.queryByRole('checkbox', { name: /Разрешить вход/ })).toBeNull();
	await choose('Включить режим хоста');
	await choose('Использовать предложенные порты');
	expect(bridge.setHost).toHaveBeenCalledWith(8443, {
		http: { ip: phone.ip, port: 8080, photos_only: true }
	});
	expect(screen.getByText(/Только съёмка/)).toBeVisible();
});

it.each(['012345', '012-345', '012 345', '012–345', '012 — 345', '012 345'])(
	'код %s с разделителями отправляет как 6 цифр, включая ноль',
	async (input) => {
		const address = host.addresses[0]!;
		bridge.inspectWorkshop.mockResolvedValue({ address, code: 'ABCD', known: false });
		render(Network, { settings: true });
		await choose('Этот компьютер');
		await choose('Вставить ссылку или IP-адрес');
		await userEvent.type(screen.getByRole('textbox', { name: 'Адрес сервера' }), address);
		await choose('Проверить адрес');
		const field = screen.getByRole('textbox', { name: 'Код с главного компьютера' });
		expect(screen.getByText(/–/)).toBeVisible();
		await userEvent.type(field, input);
		await choose('Подключиться');
		expect(bridge.useWorkshop).toHaveBeenCalledWith(address, 'ABCD', { pin: '012345' });
	}
);

it('не отправляет лишние цифры, при смене адреса убирает PIN и не подключает по старому коду', async () => {
	const user = userEvent.setup();
	const address = host.addresses[0]!;
	bridge.inspectWorkshop.mockResolvedValue({ address, code: 'ABCD', known: false });
	render(Network, { settings: true });
	await choose('Этот компьютер');
	await choose('Вставить ссылку или IP-адрес');
	const input = screen.getByRole('textbox', { name: 'Адрес сервера' });
	await user.type(input, address);
	await choose('Проверить адрес');
	const field = screen.getByRole('textbox', { name: 'Код с главного компьютера' });
	await user.click(field);
	await user.paste('012-3456');
	expect(field).toHaveAttribute('aria-invalid', 'true');
	expect(screen.getByRole('button', { name: 'Подключиться' })).toBeDisabled();
	await user.keyboard('{Enter}');
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
	await choose('Назад');
	await user.clear(screen.getByRole('textbox', { name: 'Адрес сервера' }));
	expect(screen.queryByRole('textbox', { name: 'Код с главного компьютера' })).toBeNull();
});

it('не выдаёт код на другом рабочем месте и объясняет, кто разрешает доступ', async () => {
	bridge.status.mockResolvedValue(host);
	render(Network, { settings: true, manage: false });
	await choose('Другой компьютер');
	await choose('Далее');
	expect(screen.queryByRole('button', { name: 'Показать код' })).toBeNull();
	expect(screen.getByText(/Попросите администратора/)).toBeVisible();
	expect(bridge.startDesktopPairing).not.toHaveBeenCalled();
});

it.each(['выход', 'смена токена', 'закрытие'])(
	'прерывает настройку во время проверки портов — %s',
	async (action) => {
		const pending = Promise.withResolvers<{ host: number; phone: null }>();
		bridge.checkNetworkPorts.mockReturnValue(pending.promise);
		const page = render(Network, { manage: true, settings: true });
		await choose('Другой компьютер');
		await choose('Включить режим хоста');
		expect(bridge.checkNetworkPorts).toHaveBeenCalledOnce();
		if (action === 'закрытие') page.unmount();
		else if (action === 'выход') resetSession();
		else setToken('other-user', false, 2);
		pending.resolve({ host: 8443, phone: null });
		await new Promise((resolve) => setTimeout(resolve, 0));
		clearToken();
		expect(bridge.setHost).not.toHaveBeenCalled();
	}
);

it('поздний ответ поиска не попадает в журнал следующего сотрудника', async () => {
	const pending = Promise.withResolvers<never[]>();
	bridge.findWorkshops.mockReturnValue(pending.promise);
	render(Network);
	await choose('Найти в сети');
	resetSession();
	pending.resolve([]);
	await waitFor(() => expect(screen.getByRole('button', { name: 'Найти в сети' })).toBeEnabled());
	expect(supportReport().text).not.toMatch(/поиск в местной сети/i);
});

it('при запрете копирования позволяет выделить ту же ссылку без кода', async () => {
	userEvent.setup();
	const write = vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('blocked'));
	bridge.status.mockResolvedValue(host);
	try {
		render(Network, { manage: true, settings: true });
		await choose('Другой компьютер');
		await choose('Далее');
		await choose('Скопировать ссылку');
		expect(await screen.findByText('https://192.168.10.2:8443')).toBeVisible();
		expect(bridge.startDesktopPairing).not.toHaveBeenCalled();
	} finally {
		write.mockRestore();
	}
});

it('перед копированием предлагает выбрать сеть, если у компьютера несколько адресов', async () => {
	bridge.status.mockResolvedValue({ ...host, addresses: [...host.addresses, '10.0.0.3:8443'] });
	render(Network, { manage: true, settings: true });
	await choose('Другой компьютер');
	expect(screen.queryByRole('button', { name: 'Скопировать ссылку' })).toBeNull();
	expect(screen.getByRole('button', { name: 'Далее' })).toBeDisabled();
	await userEvent.click(screen.getByRole('radio', { name: '10.0.0.3:8443' }));
	await choose('Далее');
	expect(screen.getByRole('button', { name: 'Скопировать ссылку' })).toBeEnabled();
	expect(bridge.startDesktopPairing).not.toHaveBeenCalled();
});

it('ошибка одноразового кода очищает поле, не переключая режим подключения', async () => {
	const address = '192.168.10.2:8443';
	const user = userEvent.setup();
	bridge.inspectWorkshop.mockResolvedValue({ address, code: 'ABCD', known: false });
	bridge.useWorkshop.mockRejectedValue(new Error('Нужен новый код'));
	render(Network);
	await choose('Вставить ссылку или IP-адрес');
	await user.type(await screen.findByRole('textbox', { name: 'Адрес сервера' }), address);
	await choose('Проверить адрес');
	const code = screen.getByRole('textbox', { name: 'Код с главного компьютера' });
	await user.type(code, '0012{Backspace}234');
	expect(code).toHaveValue('001–234');
	await user.keyboard('{Enter}');
	expect(await screen.findByText('Нужен новый код')).toBeVisible();
	expect(screen.getByRole('textbox', { name: 'Код с главного компьютера' })).toHaveValue('');
	expect(bridge.useWorkshop).toHaveBeenCalledExactlyOnceWith(address, 'ABCD', { pin: '001234' });
});

it('при выборе входа по HTTP требует явного согласия до запуска', async () => {
	bridge.status.mockResolvedValue(host);
	render(Network, { manage: true, settings: true });
	await choose('Телефон');
	await reviewPhone();
	expect(screen.getByRole('button', { name: 'Включить HTTP' })).toBeDisabled();
	await userEvent.click(screen.getByRole('checkbox', { name: /Разрешить вход/ }));
	expect(screen.getByRole('button', { name: 'Включить HTTP' })).toBeEnabled();
});

it('при смене сертификата во время подтверждения требует новую проверку адреса', async () => {
	const address = '192.168.10.2:8443';
	const user = userEvent.setup();
	bridge.inspectWorkshop.mockResolvedValue({ address, code: 'ABCD', known: false });
	bridge.useWorkshop.mockRejectedValue(new Error('certificate_changed'));
	render(Network);
	await choose('Вставить ссылку или IP-адрес');
	await user.type(await screen.findByRole('textbox', { name: 'Адрес сервера' }), address);
	await choose('Проверить адрес');
	await user.type(screen.getByRole('textbox', { name: 'Код с главного компьютера' }), '001234');
	await choose('Подключиться');
	expect(await screen.findByRole('alert')).toHaveTextContent('Сертификат мастерской изменился');
	expect(screen.queryByRole('textbox', { name: 'Код с главного компьютера' })).toBeNull();
	expect(screen.getByRole('button', { name: 'Проверить адрес' })).toBeEnabled();
	expect(bridge.forgetWorkshop).not.toHaveBeenCalled();
});

it('разделяет смену сервера и возврат к локальной базе на активном рабочем месте', async () => {
	bridge.status.mockResolvedValue({ mode: 'client', address: '192.168.10.2:8443', code: 'ABCD' });
	render(Network, { settings: true });
	await choose('Этот компьютер');
	expect(screen.queryByRole('checkbox')).toBeNull();
	await choose('Подключиться к другой мастерской');
	expect(screen.queryByRole('button', { name: 'Вернуться к локальной базе' })).toBeNull();
	await choose('К выбору задачи');
	await choose('Этот компьютер');
	await choose('Вернуться к локальной базе');
	expect(screen.queryByRole('button', { name: 'Найти в сети' })).toBeNull();
	expect(bridge.leaveWorkshop).not.toHaveBeenCalled();
	await choose('Назад');
	expect(screen.getByRole('button', { name: 'Подключиться к другой мастерской' })).toBeVisible();
});

it('до входа можно вернуться к текущему подключению из выбора другого сервера', async () => {
	bridge.status.mockResolvedValue({ mode: 'client', address: '192.168.10.2:8443', code: 'ABCD' });
	render(Network);
	await choose('Подключиться к другой мастерской');
	await choose('Назад');
	expect(screen.getByRole('button', { name: 'Вернуться к локальной базе' })).toBeVisible();
});

it('при сбое отдельного HTTPS сохраняет ручной вход через основной адрес', async () => {
	bridge.status.mockResolvedValue({ ...host, phone_problem: 'Порт занят' });
	render(Network, { settings: true });
	await choose('Телефон');
	await choose('Войти через основной адрес HTTPS');
	expect(screen.getByRole('button', { name: 'Подключить телефон' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Отключить HTTPS' })).toBeNull();
});

it('после возврата с сервера на компьютер убирает старые данные без сообщения об отказе', async () => {
	bridge.status.mockResolvedValue({
		mode: 'client',
		address: '203.0.113.44:8443',
		code: 'ABCD',
		vps_archived: true
	});
	setToken('test-session', false, 1);
	mockIPC((name) =>
		name === 'vps_status'
			? {
					stage: 'ready',
					ip: '203.0.113.44',
					operation_id: 'test',
					remembered: true,
					actions: ['diagnose']
				}
			: undefined
	);
	try {
		render(Network, { settings: true, manage: true });
		await choose('Мой сервер');
		await choose('Управление сервером');
		await choose('Вернуться на этот компьютер');
		await choose('Остановить и перенести');
		await waitFor(() => expect(screen.queryByText('203.0.113.44')).toBeNull());
		expect(screen.queryByRole('alert')).toBeNull();
		expect(screen.getByRole('status')).toHaveTextContent(/Открываем мастерскую/);
	} finally {
		clearToken();
		leaveDesktop();
	}
});
