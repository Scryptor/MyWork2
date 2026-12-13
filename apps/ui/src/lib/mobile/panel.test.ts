import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import Panel from './MobileTicketPanel.svelte';
const net = vi.hoisted(() => ({ status: vi.fn() }));
const api = vi.hoisted(() => ({ createTicket: vi.fn(), revokeTicket: vi.fn() }));
vi.mock('#lib/platform/network.js', () => net);
vi.mock('#lib/platform/tauri.js', () => ({ isTauri: () => true }));
vi.mock('#lib/api/mobile.js', () => ({
	createTicket: async (...args: unknown[]) => {
		const ticket = await api.createTicket(...args);
		return { ...ticket, revoke: () => api.revokeTicket(ticket.code) };
	}
}));
const code = 'ba'.repeat(32);
beforeEach(() => {
	vi.resetAllMocks();
	net.status.mockResolvedValue({ mode: 'client', address: 'mywork.example:443' });
	api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: '000752' });
	api.revokeTicket.mockResolvedValue(undefined);
});
afterEach(() => vi.useRealTimers());

it('в начале выбирает адрес с сертификатом телефона и сохраняет порт в QR', async () => {
	net.status.mockResolvedValue({
		mode: 'host',
		port: 8443,
		addresses: ['192.168.10.2:8443'],
		phone: {
			ip: '192.168.10.2',
			hostname: '192.168.10.2',
			port: 9443,
			fingerprint: 'AB'.repeat(32)
		}
	});
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByRole('img', { name: 'QR-код для входа' });
	expect(screen.getByRole('combobox', { name: 'Адрес мастерской для телефона' })).toHaveTextContent(
		'https://192.168.10.2:9443'
	);
	expect(screen.queryByText(/без шифрования/)).toBeNull();
});

it('показывает предупреждение у QR по HTTP и обновляет адрес при отключении HTTP', async () => {
	const host = { mode: 'host', addresses: ['192.168.10.2:8443'], port: 8443 };
	net.status
		.mockResolvedValueOnce({
			...host,
			http: { ip: '192.168.10.2', port: 80, photos_only: true }
		})
		.mockResolvedValue(host);
	render(Panel, { props: { target: { kind: 'draft', draft_key: 'test' } } });
	await screen.findByRole('img', { name: 'QR-код для съёмки' });
	expect(screen.getByRole('combobox', { name: 'Адрес мастерской для телефона' })).toHaveTextContent(
		'http://192.168.10.2'
	);
	expect(screen.getByText(/без шифрования/)).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText('https://192.168.10.2:8443')).toBeVisible();
	expect(screen.queryByText(/без шифрования/)).toBeNull();
	expect(screen.getByRole('img', { name: 'QR-код для съёмки' })).toBeVisible();
	expect(api.revokeTicket).toHaveBeenCalledWith(code);
});

it('если хост остановлен, обновление отзывает прежний код и не выдаёт новый', async () => {
	net.status
		.mockResolvedValueOnce({ mode: 'host', addresses: ['192.168.10.2:8443'] })
		.mockResolvedValue({ mode: 'local', problem: null });
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByRole('img', { name: 'QR-код для входа' });
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText(/включите режим хоста/)).toBeVisible();
	expect(screen.queryByRole('img')).toBeNull();
	expect(api.revokeTicket).toHaveBeenCalledWith(code);
	expect(api.createTicket).toHaveBeenCalledOnce();
});

it('не создаёт приглашение в режиме без сети', async () => {
	net.status.mockResolvedValue({ mode: 'local', problem: null });
	render(Panel, { props: { target: { kind: 'login' } } });
	expect(await screen.findByText(/включите режим хоста/)).toBeVisible();
	expect(api.createTicket).not.toHaveBeenCalled();
});
it('показывает код сотрудника, отзывает старый при обновлении и новый при закрытии', async () => {
	const second = 'c0'.repeat(32);
	api.createTicket
		.mockResolvedValueOnce({ code, ttl_seconds: 90, pin: '000752' })
		.mockResolvedValueOnce({ code: second, ttl_seconds: 90, pin: '123456' });
	const { unmount } = render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByRole('img', { name: 'QR-код для входа' });
	expect(screen.getByText('000752')).toBeVisible();
	expect(screen.queryByText(new RegExp(code))).toBeNull();
	expect(api.createTicket).toHaveBeenCalledOnce();
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText('123456')).toBeVisible();
	expect(api.revokeTicket).toHaveBeenCalledWith(code);
	unmount();
	await waitFor(() => expect(api.revokeTicket).toHaveBeenCalledWith(second));
});
it('закрытие во время выдачи дожидается отзыва опоздавшего билета', async () => {
	const response = Promise.withResolvers<{ code: string; ttl_seconds: number; pin: null }>();
	api.createTicket.mockReturnValue(response.promise);
	const onclose = vi.fn();
	const { unmount } = render(Panel, {
		props: { target: { kind: 'order', order_id: 12 }, onclose }
	});
	await waitFor(() => expect(api.createTicket).toHaveBeenCalledOnce());
	unmount();
	response.resolve({ code, ttl_seconds: 90, pin: null });
	await waitFor(() => expect(api.revokeTicket).toHaveBeenCalledWith(code));
	expect(onclose).toHaveBeenCalledOnce();
});
it('на фото не показывает PIN и убирает QR по абсолютному сроку при возвращении', async () => {
	const now = Date.now();
	const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
	try {
		api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: null });
		render(Panel, { props: { target: { kind: 'draft', draft_key: 'test' } } });
		await screen.findByRole('img', { name: 'QR-код для съёмки' });
		expect(screen.queryByText(/шесть цифр/i)).toBeNull();
		clock.mockReturnValue(now + 95_000);
		document.dispatchEvent(new Event('visibilitychange'));
		await waitFor(() => expect(screen.queryByRole('img')).toBeNull());
		expect(api.revokeTicket).not.toHaveBeenCalled();
	} finally {
		clock.mockRestore();
	}
});

it('после возврата из кэша страницы не показывает отозванный QR и позволяет выпустить новый', async () => {
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000752');
	window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
	window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
	await waitFor(() => expect(screen.queryByRole('img')).toBeNull());
	expect(screen.queryByText('000752')).toBeNull();
	await waitFor(() => expect(api.revokeTicket).toHaveBeenCalledOnce());
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText('000752')).toBeVisible();
	expect(api.createTicket).toHaveBeenCalledTimes(2);
});
