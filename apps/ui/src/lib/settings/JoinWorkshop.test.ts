import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession, trackQueue } from '#lib/app/session-reset.js';
import { trace, withOperation, supportReport } from '#lib/support/journal.js';
import JoinWorkshop from './JoinWorkshop.svelte';

const bridge = vi.hoisted(() => ({
	findWorkshops: vi.fn(),
	inspectWorkshop: vi.fn(),
	forgetWorkshop: vi.fn(),
	useWorkshop: vi.fn()
}));
vi.mock('#lib/platform/network.js', () => bridge);

const address = '192.168.10.2:8444';
const candidate = {
	address,
	code: 'AA00 BB11 CC22 DD33',
	known: false,
	vps: false,
	changed: false
};
const paste = 'Вставить ссылку или IP-адрес';
const addressLabel = 'Адрес сервера';
const pinLabel = 'Код с главного компьютера';
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));
const field = (name: string) => screen.getByRole('textbox', { name });
const step = (number: number) =>
	expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', String(number));
const start = (direct = false) => render(JoinWorkshop, { busy: '', error: '', direct });

beforeEach(() => {
	vi.resetAllMocks();
	bridge.inspectWorkshop.mockResolvedValue(candidate);
});
afterEach(() => {
	clearToken();
});

it('показывает один шаг за раз, при возврате из списка сохраняет результаты, но сбрасывает код', async () => {
	bridge.findWorkshops.mockResolvedValue([{ address, name: 'Основной' }]);
	start();
	step(1);
	expect(button(paste)).toBeVisible();
	expect(screen.queryByRole('textbox')).toBeNull();
	await click('Найти в сети');
	step(2);
	expect(button('Основной')).toHaveAccessibleDescription(address);
	expect(screen.queryByRole('textbox')).toBeNull();
	await click('Основной');
	step(3);
	expect(bridge.inspectWorkshop).toHaveBeenCalledWith(address);
	expect(screen.getByText(address)).toBeVisible();
	await userEvent.type(field(pinLabel), '012-345');
	expect(button('Подключиться')).toBeEnabled();
	await click('Назад');
	step(2);
	await click('Основной');
	expect(bridge.findWorkshops).toHaveBeenCalledTimes(1);
	expect(bridge.inspectWorkshop).toHaveBeenCalledTimes(2);
	expect(field(pinLabel)).toHaveValue('');
	expect(button('Подключиться')).toBeDisabled();
	await click('Назад');
	await click('Назад');
	step(1);
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
});

it('после пустого поиска объясняет, как ввести ссылку с IP-адресом и портом', async () => {
	bridge.findWorkshops.mockResolvedValue([]);
	start();
	await click('Найти в сети');
	expect(screen.getByText(/не найден/i)).toBeVisible();
	await click(paste);
	step(2);
	expect(screen.getByText(/IP-адрес.*порт/)).toBeVisible();
	expect(screen.getByText(/вставьте приглашение/i)).toBeVisible();
	expect(button('Проверить адрес')).toBeDisabled();
	const link = 'https://' + address;
	await userEvent.type(field(addressLabel), link + '{Enter}');
	expect(bridge.inspectWorkshop).toHaveBeenCalledWith(link);
	expect(screen.queryByRole('textbox', { name: addressLabel })).toBeNull();
	await click('Назад');
	expect(field(addressLabel)).toHaveValue(address);
	await userEvent.clear(field(addressLabel));
	await userEvent.keyboard('{Enter}');
	expect(bridge.inspectWorkshop).toHaveBeenCalledTimes(1);
});

it('после ручного переноса фокусирует поле, заменяет приглашение адресом и объясняет код VPS', async () => {
	bridge.inspectWorkshop.mockResolvedValue({ ...candidate, vps: true });
	start(true);
	step(2);
	expect(field(addressLabel)).toHaveFocus();
	await userEvent.type(field(addressLabel), 'MW1.example');
	await click('Проверить адрес');
	step(3);
	expect(screen.getByText(address)).toBeVisible();
	expect(screen.getByText(candidate.code)).toBeVisible();
	expect(screen.getByText(/владельц.*VPS/i)).toBeVisible();
	expect(screen.queryByRole('textbox')).toBeNull();
	expect(screen.queryByRole('button', { name: 'Ввести шесть цифр' })).toBeNull();
	await click('Код совпадает, подключиться');
	expect(bridge.useWorkshop).toHaveBeenCalledExactlyOnceWith(address, candidate.code, {
		manual: true
	});
	expect(supportReport().text).not.toContain('MW1.example');
});

it('не принимает позднюю проверку адреса после смены сотрудника', async () => {
	const pending = Promise.withResolvers<typeof candidate>();
	bridge.inspectWorkshop.mockReturnValue(pending.promise);
	start(true);
	await userEvent.type(field(addressLabel), address);
	await click('Проверить адрес');
	expect(button('Назад')).toBeDisabled();
	setToken('new-user', false, 1);
	pending.resolve(candidate);
	await waitFor(() => step(1));
	expect(screen.queryByRole('textbox')).toBeNull();
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
});

it('перед подключением к знакомому серверу проверяет, кто подтвердил адрес', async () => {
	bridge.inspectWorkshop.mockResolvedValue({ ...candidate, known: true });
	start(true);
	await userEvent.type(field(addressLabel), address + '{Enter}');
	step(3);
	expect(screen.getByText(/по сохранённому сертификату/)).toBeVisible();
	expect(screen.queryByRole('textbox')).toBeNull();
	setToken('new-user', false, 1);
	await click('Подключиться');
	step(1);
	expect(bridge.useWorkshop).not.toHaveBeenCalled();
});

it('после смены сертификата в момент подключения предлагает проверку заново', async () => {
	bridge.useWorkshop.mockRejectedValue(withOperation(new Error('certificate_changed'), 'switch'));
	trace('network', 'use_workshop · ' + address, true, 'switch');
	start();
	await click(paste);
	await userEvent.type(field(addressLabel), address + '{Enter}');
	await userEvent.type(field(pinLabel), '000123{Enter}');
	await waitFor(() => step(2));
	expect(field(addressLabel)).toHaveValue(address);
	expect(bridge.useWorkshop).toHaveBeenCalledExactlyOnceWith(address, candidate.code, {
		pin: '000123'
	});
	expect(bridge.forgetWorkshop).not.toHaveBeenCalled();
	const { text } = supportReport('network', 'failure');
	expect(text).toContain('use_workshop');
	expect(text).toContain(address);
	expect(text).not.toContain('000123');
	await click('Проверить адрес');
	expect(field(pinLabel)).toHaveValue('');
	expect(bridge.inspectWorkshop).toHaveBeenCalledTimes(2);
});

it.each(['выход', 'другой токен', 'закрытие'])(
	'отменяет подключение во время сохранения правок — %s',
	async (action) => {
		const pending = Promise.withResolvers<boolean>();
		const flush = vi.fn(() => pending.promise);
		const release = trackQueue({ flush, discard: vi.fn(), unsaved: () => false });
		try {
			const view = start();
			await click(paste);
			await userEvent.type(field(addressLabel), address + '{Enter}');
			await userEvent.type(field(pinLabel), '001234');
			await click('Подключиться');
			expect(flush).toHaveBeenCalledOnce();
			if (action === 'закрытие') view.unmount();
			else if (action === 'выход') resetSession();
			else setToken('another-user', false, 2);
			pending.resolve(true);
			await new Promise((resolve) => setTimeout(resolve, 0));
			expect(bridge.useWorkshop).not.toHaveBeenCalled();
		} finally {
			release();
		}
	}
);

it('после ручного переноса для самостоятельного сервера сразу сверяет длинный код', async () => {
	start(true);
	await userEvent.type(field(addressLabel), 'https://shop.example');
	await click('Проверить адрес');
	expect(screen.getByText(candidate.code)).toBeVisible();
	expect(screen.getByText(/администратор.*сервер/i)).toBeVisible();
	expect(screen.queryByRole('textbox')).toBeNull();
	await click('Назад');
	await click('Назад');
	await click('Вставить ссылку или IP-адрес');
	await userEvent.type(field(addressLabel), address);
	await click('Проверить адрес');
	expect(field('Код с главного компьютера')).toBeVisible();
});

it('при смене сертификата показывает в последней ошибке проверенный адрес без кода', async () => {
	trace('network', 'inspect_workshop · ' + address, false, 'attempt');
	bridge.inspectWorkshop.mockResolvedValue(
		withOperation({ ...candidate, changed: true }, 'attempt')
	);
	start(true);
	await userEvent.type(field(addressLabel), address + '{Enter}');
	const { text } = supportReport('network', 'failure');
	expect(text).toContain('inspect_workshop');
	expect(text).toContain(address);
	expect(text).not.toContain(candidate.code);
});
