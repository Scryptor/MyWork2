import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import DesktopInvite from './DesktopInvite.svelte';

const bridge = vi.hoisted(() => ({
	startDesktopPairing: vi.fn(),
	cancelDesktopPairing: vi.fn(),
	desktopPairingActive: vi.fn()
}));
vi.mock('#lib/platform/network.js', () => bridge);

const address = '192.168.10.2:8443';
const second = '10.91.12.2:8443';
const host = {
	mode: 'host' as const,
	port: 8443,
	addresses: [address],
	code: 'F10E 9900 A8F0 C102',
	discoverable: true
};
const ticket = { id: 'one', pin: '012345', ttl_seconds: 90 };
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));

beforeEach(() => {
	vi.resetAllMocks();
	bridge.startDesktopPairing.mockResolvedValue(ticket);
	bridge.desktopPairingActive.mockResolvedValue(true);
});
afterEach(() => {
	vi.restoreAllMocks();
});

it('keeps IP selection, the full link and generating a code on separate steps', async () => {
	const user = userEvent.setup();
	const clipboard = vi.spyOn(navigator.clipboard, 'writeText');
	const onfinish = vi.fn();
	render(DesktopInvite, {
		host: { ...host, addresses: [address, second] },
		manage: true,
		onfinish
	});
	expect(screen.getByText('Шаг 1 из 3')).toBeVisible();
	expect(button('Далее')).toBeDisabled();
	expect(screen.queryByRole('button', { name: 'Скопировать ссылку' })).toBeNull();
	await user.click(screen.getByRole('radio', { name: second }));
	await user.click(button('Далее'));
	expect(screen.getByText('Шаг 2 из 3')).toBeVisible();
	expect(screen.getByRole('heading', { level: 2 })).toHaveFocus();
	expect(screen.getByText('https://' + second)).toBeVisible();
	expect(screen.getByText(/Найти в сети/)).toBeVisible();
	await user.click(button('Скопировать ссылку'));
	expect(clipboard).toHaveBeenCalledWith('https://' + second);
	expect(bridge.startDesktopPairing).not.toHaveBeenCalled();
	await user.click(button('Показать код'));
	expect(screen.getByText('Шаг 3 из 3')).toBeVisible();
	expect(screen.getByRole('heading', { level: 2 })).toHaveFocus();
	expect(screen.getByText('012–345')).toBeVisible();
	expect(screen.getByText('Осталось 1:30')).toBeVisible();
	expect(onfinish).not.toHaveBeenCalled();
	await user.click(button('Готово'));
	expect(bridge.cancelDesktopPairing).toHaveBeenCalledExactlyOnceWith(ticket.id);
	expect(onfinish).toHaveBeenCalledOnce();
});

it('prefills a unique address but keeps the explanation and host controls on step one', async () => {
	const onstop = vi.fn();
	render(DesktopInvite, { host: { ...host, addresses: [address, address] }, manage: true, onstop });
	expect(screen.queryByRole('radio')).toBeNull();
	expect(button('Далее')).toBeEnabled();
	expect(screen.queryByRole('button', { name: 'Отключить режим хоста' })).toBeNull();
	await click('Управление доступом');
	await click('Отключить режим хоста');
	expect(onstop).toHaveBeenCalledOnce();
});

it('supports manual copying, discovery failure and older versions on the link step', async () => {
	const user = userEvent.setup();
	vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error());
	render(DesktopInvite, { host: { ...host, discoverable: false }, manage: true });
	await user.click(button('Далее'));
	expect(screen.getByText(/Поиск по сети недоступен/)).toBeVisible();
	expect(screen.queryByText(/Найти в сети/)).toBeNull();
	await user.click(button('Скопировать ссылку'));
	expect(screen.getByText(/Не удалось скопировать ссылку/)).toBeVisible();
	expect(screen.getByText('https://' + address)).toBeVisible();
	await user.click(button('Длинный код для старых версий'));
	expect(screen.getByText(host.code)).toBeVisible();
	await user.click(button('Назад'));
	await user.click(button('Далее'));
	expect(screen.queryByText(/Не удалось скопировать ссылку/)).toBeNull();
	expect(bridge.startDesktopPairing).not.toHaveBeenCalled();
});

it('cannot advance without a local address and still allows stopping the host', async () => {
	render(DesktopInvite, { host: { ...host, addresses: [] }, manage: true, onstop: vi.fn() });
	expect(screen.getByText(/Локальная сеть не найдена/)).toBeVisible();
	expect(button('Далее')).toBeDisabled();
	expect(button('Управление доступом')).toBeEnabled();
});

it('lets a non-manager share the link, without showing codes or host controls', async () => {
	render(DesktopInvite, { host, manage: false, onstop: vi.fn() });
	expect(screen.queryByRole('button', { name: 'Управление доступом' })).toBeNull();
	await click('Далее');
	expect(button('Скопировать ссылку')).toBeEnabled();
	expect(screen.getByText(/Попросите администратора/)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Показать код' })).toBeNull();
	expect(screen.queryByText(host.code)).toBeNull();
});

it('blocks interactions while the network is busy and revokes a code on permission loss', async () => {
	const view = render(DesktopInvite, { host, manage: true, disabled: true });
	expect(button('Далее')).toBeDisabled();
	await view.rerender({ disabled: false });
	await click('Далее');
	await click('Показать код');
	await view.rerender({ manage: false });
	expect(screen.queryByText('012–345')).toBeNull();
	expect(bridge.cancelDesktopPairing).toHaveBeenCalledExactlyOnceWith(ticket.id);
});

it('revokes each code on back, cancel or exit and issues a new one only on request', async () => {
	const view = render(DesktopInvite, { host, manage: true });
	await click('Далее');
	await click('Показать код');
	await click('Назад');
	expect(screen.getByRole('heading', { level: 2 })).toHaveFocus();
	expect(bridge.cancelDesktopPairing).toHaveBeenCalledExactlyOnceWith(ticket.id);
	expect(screen.queryByText('012–345')).toBeNull();
	await click('Показать код');
	await click('Отменить код');
	expect(screen.queryByText('012–345')).toBeNull();
	expect(screen.getByText(/Код отменён/)).toBeVisible();
	expect(screen.queryByText(/После перезапуска/)).toBeNull();
	expect(bridge.startDesktopPairing).toHaveBeenCalledTimes(2);
	await click('Показать новый код');
	view.unmount();
	expect(bridge.cancelDesktopPairing).toHaveBeenCalledTimes(3);
});

it('revokes a late reply if the user left before the code was issued', async () => {
	const pending = Promise.withResolvers<typeof ticket>();
	bridge.startDesktopPairing.mockReturnValueOnce(pending.promise);
	const view = render(DesktopInvite, { host, manage: true });
	await click('Далее');
	await click('Показать код');
	view.unmount();
	pending.resolve(ticket);
	await waitFor(() =>
		expect(bridge.cancelDesktopPairing).toHaveBeenCalledExactlyOnceWith(ticket.id)
	);
});

it.each(['expired', 'used'])('hides the %s code without claiming success', async (reason) => {
	const onfinish = vi.fn();
	render(DesktopInvite, { host, manage: true, onfinish });
	await click('Далее');
	await click('Показать код');
	if (reason === 'expired') vi.spyOn(Date, 'now').mockReturnValue(Date.now() + 91000);
	else bridge.desktopPairingActive.mockResolvedValue(false);
	document.dispatchEvent(new Event('visibilitychange'));
	expect(await screen.findByText(/Код больше не действует/)).toBeVisible();
	if (reason === 'used') expect(screen.getByText(/Если.*окно входа/)).toBeVisible();
	expect(screen.queryByText('012–345')).toBeNull();
	expect(onfinish).not.toHaveBeenCalled();
	expect(button('Показать новый код')).toBeEnabled();
});

it('keeps the link on issue failure and warns when revocation could not be confirmed', async () => {
	bridge.startDesktopPairing.mockRejectedValueOnce(new Error('Не удалось создать код'));
	bridge.cancelDesktopPairing.mockRejectedValueOnce(new Error());
	const onfinish = vi.fn();
	render(DesktopInvite, { host, manage: true, onfinish });
	await click('Далее');
	await click('Показать код');
	expect(screen.getByText('Не удалось создать код')).toBeVisible();
	expect(screen.getByText('https://' + address)).toBeVisible();
	await click('Показать код');
	await click('Готово');
	expect(screen.getByText(/Отменить код не удалось/)).toBeVisible();
	expect(onfinish).not.toHaveBeenCalled();
	expect(screen.queryByText('012–345')).toBeNull();
});

it('can refresh the host after restoring Wi-Fi', async () => {
	const onrefresh = vi.fn();
	render(DesktopInvite, { host: { ...host, addresses: [] }, manage: true, onrefresh });
	await click('Обновить список');
	expect(onrefresh).toHaveBeenCalledOnce();
});
