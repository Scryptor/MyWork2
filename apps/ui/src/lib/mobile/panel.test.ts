import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { resetSupport, supportReport } from '#lib/support/journal.js';
import * as address from './address.js';
import Panel from './MobileTicketPanel.svelte';
const net = vi.hoisted(() => ({ status: vi.fn() }));
const events = vi.hoisted(() => ({
	watchListChanges: vi.fn<(topic: string, refresh: () => void) => () => void>()
}));
vi.mock('#lib/api/order-events.js', () => events);
const api = vi.hoisted(() => ({ createTicket: vi.fn(), revokeTicket: vi.fn(), status: vi.fn() }));
vi.mock('#lib/platform/network.js', () => net);
vi.mock('#lib/platform/tauri.js', () => ({ isTauri: () => true }));
vi.mock('#lib/api/mobile.js', () => ({
	createTicket: async (...args: unknown[]) => {
		const ticket = await api.createTicket(...args);
		return { ...ticket, status: api.status, revoke: () => api.revokeTicket(ticket.code) };
	}
}));
const code = 'ba'.repeat(32);
beforeEach(() => {
	resetSupport();
	vi.resetAllMocks();
	events.watchListChanges.mockReturnValue(vi.fn());
	net.status.mockResolvedValue({ mode: 'client', address: 'mywork.example:443' });
	api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: '000752' });
	api.revokeTicket.mockResolvedValue(undefined);
	api.status.mockResolvedValue({ kind: 'pending' });
});
afterEach(() => {
	vi.restoreAllMocks();
	vi.useRealTimers();
});

function checkNow() {
	document.dispatchEvent(new Event('visibilitychange'));
}

it('после входа убирает QR, PIN и отсчёт, даже если первая проверка была без связи', async () => {
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	api.status.mockRejectedValueOnce(new Error('offline'));
	checkNow();
	await waitFor(() => expect(api.status).toHaveBeenCalledOnce());
	expect(screen.getByText('000–752')).toBeVisible();
	api.status.mockResolvedValue({ kind: 'signed_in' });
	checkNow();
	expect(await screen.findByText('Телефон подключён')).toBeVisible();
	expect(screen.queryByRole('img')).toBeNull();
	expect(screen.queryByText('000–752')).toBeNull();
	expect(screen.queryByText(/Осталось/)).toBeNull();
	checkNow();
	expect(api.status).toHaveBeenCalledTimes(2);
});

it('недействительный код не подтверждает вход и допускает перевыпуск', async () => {
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	api.status.mockResolvedValue({ kind: 'closed' });
	checkNow();
	expect(await screen.findByText(/QR-код больше не действует/)).toBeVisible();
	expect(screen.queryByText('Телефон подключён')).toBeNull();
	expect(screen.queryByText('000–752')).toBeNull();
	expect(screen.getByRole('button', { name: 'Новый QR-код' })).toBeEnabled();
});

it('на прежней версии сервера оставляет QR с таймером без повторных запросов статуса', async () => {
	api.status.mockRejectedValue(new ApiError(404, 'not_found', '', null));
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	checkNow();
	await tick();
	checkNow();
	expect(api.status).toHaveBeenCalledOnce();
	expect(screen.getByText('000–752')).toBeVisible();
	expect(screen.getByText(/Осталось/)).toBeVisible();
	expect(screen.queryByText('Телефон подключён')).toBeNull();
});

it('при возвращении после истечения QR проверяет, успел ли телефон войти', async () => {
	const now = Date.now();
	const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
	try {
		render(Panel, { props: { target: { kind: 'login' } } });
		await screen.findByText('000–752');
		clock.mockReturnValue(now + 95_000);
		api.status.mockResolvedValue({ kind: 'signed_in' });
		checkNow();
		expect(await screen.findByText('Телефон подключён')).toBeVisible();
		expect(screen.queryByText('000–752')).toBeNull();
	} finally {
		clock.mockRestore();
	}
});

it('при перевыпуске отменяет проверку предыдущего QR и игнорирует запоздалый успех', async () => {
	const old = Promise.withResolvers<{ kind: 'signed_in' }>();
	api.status.mockReturnValueOnce(old.promise);
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	checkNow();
	checkNow();
	expect(api.status).toHaveBeenCalledOnce();
	const signal: AbortSignal = api.status.mock.calls[0]![0];
	api.createTicket.mockResolvedValue({ code: 'dc'.repeat(32), ttl_seconds: 90, pin: '123456' });
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	await screen.findByText('123–456');
	expect(signal.aborted).toBe(true);
	old.resolve({ kind: 'signed_in' });
	await old.promise;
	await tick();
	expect(screen.getByText('123–456')).toBeVisible();
	expect(screen.queryByText('Телефон подключён')).toBeNull();
});

it('открытие камеры убирает QR, но не отзывает доступ до закрытия окна', async () => {
	api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: null });
	api.status.mockResolvedValue({ kind: 'camera', ttl_seconds: 600 });
	const { unmount } = render(Panel, { props: { target: { kind: 'order', order_id: 12 } } });
	await screen.findByRole('img', { name: 'QR-код для съёмки' });
	checkNow();
	expect(await screen.findByText('Телефон подключён')).toBeVisible();
	expect(screen.queryByRole('img')).toBeNull();
	expect(api.revokeTicket).not.toHaveBeenCalled();
	unmount();
	await waitFor(() => expect(api.revokeTicket).toHaveBeenCalledWith(code));
});

it('после последнего снимка убирает подтверждение и оставшееся время съёмки', async () => {
	api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: null });
	api.status.mockResolvedValueOnce({ kind: 'camera', ttl_seconds: 600 });
	render(Panel, { props: { target: { kind: 'order', order_id: 12 } } });
	await screen.findByRole('img', { name: 'QR-код для съёмки' });
	checkNow();
	await screen.findByText('Телефон подключён');
	expect(events.watchListChanges).toHaveBeenCalledWith('photo', expect.any(Function));
	api.status.mockResolvedValue({ kind: 'closed' });
	const [, onPhoto] = events.watchListChanges.mock.calls[0]!;
	onPhoto();
	expect(await screen.findByText(/Съёмка завершена/)).toBeVisible();
	expect(screen.queryByText('Телефон подключён')).toBeNull();
	expect(screen.queryByText(/Осталось/)).toBeNull();
});

it('в начале выбирает адрес с сертификатом телефона и сохраняет порт в QR', async () => {
	const rows = vi.spyOn(address, 'qrRows');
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
	const qr = await screen.findByRole('img', { name: 'QR-код для входа' });
	const original = qr.querySelector('path')?.getAttribute('d');
	expect(original).toMatch(/^M/);
	expect(rows).toHaveBeenLastCalledWith('https://192.168.10.2:9443/pair#' + code);
	expect(screen.getByText('https://192.168.10.2:9443')).toBeVisible();
	expect(screen.queryByRole('combobox')).toBeNull();
	expect(screen.getByRole('button', { name: 'Изменить адрес' })).toHaveAttribute(
		'aria-expanded',
		'false'
	);
	expect(screen.queryByText(/без шифрования/)).toBeNull();
	await clickButton('Изменить адрес');
	expect(screen.getByText(/снова отсканируйте QR-код/)).toBeVisible();
	const field = screen.getByRole('combobox', { name: 'Сетевой адрес для телефона' });
	Element.prototype.scrollIntoView ??= () => {};
	field.focus();
	await userEvent.keyboard('{Enter}{ArrowDown}{Enter}');
	expect(field).toHaveTextContent('https://192.168.10.2:8443');
	expect(rows).toHaveBeenLastCalledWith('https://192.168.10.2:8443/pair#' + code);
	const changed = qr.querySelector('path')?.getAttribute('d');
	expect(changed).toMatch(/^M/);
	expect(changed).not.toBe(original);
	expect(screen.getByText('000–752')).toBeVisible();
	expect(api.createTicket).toHaveBeenCalledOnce();
	expect(api.revokeTicket).not.toHaveBeenCalled();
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
	expect(screen.getByText('http://192.168.10.2')).toBeVisible();
	expect(screen.queryByRole('combobox')).toBeNull();
	expect(screen.getByText(/без шифрования/)).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText('https://192.168.10.2:8443')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Изменить адрес' })).toBeNull();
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
	expect(screen.getByText('000–752')).toBeVisible();
	expect(screen.queryByText(new RegExp(code))).toBeNull();
	expect(api.createTicket).toHaveBeenCalledOnce();
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText('123–456')).toBeVisible();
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
	await screen.findByText('000–752');
	window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
	window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
	await waitFor(() => expect(screen.queryByRole('img')).toBeNull());
	expect(screen.queryByText('000–752')).toBeNull();
	await waitFor(() => expect(api.revokeTicket).toHaveBeenCalledOnce());
	await userEvent.click(screen.getByRole('button', { name: 'Новый QR-код' }));
	expect(await screen.findByText('000–752')).toBeVisible();
	expect(api.createTicket).toHaveBeenCalledTimes(2);
});

async function clickButton(name: string) {
	const button = screen.getByRole('button', { name });
	// После закрытия вложенного диалога слой снимает блокировку в следующем кадре.
	await waitFor(() => expect(getComputedStyle(button).pointerEvents).not.toBe('none'));
	await userEvent.click(button);
}
const showHelp = () => clickButton('Не получается подключиться?');

it('во время ожидания проверяет связь отдельно от входа и возвращает прежний QR', async () => {
	render(Panel, { props: { target: { kind: 'login' } } });
	const qr = await screen.findByRole('img', { name: 'QR-код для входа' });
	await showHelp();
	expect(await screen.findByRole('heading', { name: 'Что сейчас на телефоне?' })).toBeVisible();
	await clickButton('Страница долго загружается');
	expect(screen.getByText(/Wi-Fi мастерской/)).toBeVisible();
	await clickButton('Проверить связь с телефона');
	expect(await screen.findByRole('img', { name: 'QR-код для проверки связи' })).toBeVisible();
	expect(screen.getByText('https://mywork.example/pair?check=1')).toBeVisible();
	await clickButton('Страница открылась');
	expect(screen.getByText(/Вы подтвердили/)).toBeVisible();
	expect(screen.queryByText('Телефон подключён')).toBeNull();
	await clickButton('Вернуться к QR-коду');
	expect(await screen.findByRole('img', { name: 'QR-код для входа' })).toBe(qr);
	expect(screen.getByText('000–752')).toBeVisible();
	expect(api.createTicket).toHaveBeenCalledOnce();
	expect(api.revokeTicket).not.toHaveBeenCalled();
});

it('при долгом ожидании подсказывает через 15 секунд и учитывает вход во время помощи', async () => {
	const now = Date.now();
	const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
	try {
		render(Panel, { props: { target: { kind: 'login' } } });
		await screen.findByText('000–752');
		clock.mockReturnValue(now + 14_999);
		checkNow();
		await tick();
		expect(screen.queryByText(/Пока ждём/)).toBeNull();
		clock.mockReturnValue(now + 15_000);
		checkNow();
		expect(await screen.findByText(/Пока ждём/)).toBeVisible();
		await showHelp();
		await clickButton('Не получается ввести код');
		expect(supportReport('phone').text).toContain('Проблема с вводом кода');
		expect(screen.getByText(/90 секунд/)).toBeVisible();
		api.status.mockResolvedValue({ kind: 'signed_in' });
		checkNow();
		expect(await screen.findByText(/Сервер подтвердил вход/)).toBeVisible();
		await clickButton('Вернуться к подключению');
		expect(await screen.findByText('Телефон подключён')).toBeVisible();
		expect(screen.queryByText(/Пока ждём/)).toBeNull();
		expect(api.createTicket).toHaveBeenCalledOnce();
		expect(api.revokeTicket).not.toHaveBeenCalled();
	} finally {
		clock.mockRestore();
	}
});

it('показывает истечение QR в помощи, журнал доступен при отрицательном ответе', async () => {
	const now = Date.now();
	const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
	try {
		render(Panel, { props: { target: { kind: 'login' } } });
		await screen.findByText('000–752');
		await showHelp();
		await clickButton('Страница долго загружается');
		await clickButton('Проверить связь с телефона');
		clock.mockReturnValue(now + 95_000);
		checkNow();
		await clickButton('Не открылась');
		const help = screen.getByRole('dialog');
		expect(help).toHaveTextContent('Срок QR-кода истёк');
		expect(help).toHaveTextContent('Журнал для поддержки');
		expect(help).toHaveTextContent('Причина пока неизвестна');
		expect(screen.queryByText('000–752')).toBeNull();
		await clickButton('Вернуться к подключению');
		expect(await screen.findByRole('button', { name: 'Новый QR-код' })).toBeEnabled();
		expect(api.createTicket).toHaveBeenCalledOnce();
	} finally {
		clock.mockRestore();
	}
});

it('отличает зависший запрос статуса от ожидания и игнорирует запоздалый ответ', async () => {
	vi.useFakeTimers();
	const old = Promise.withResolvers<{ kind: 'signed_in' }>();
	api.status.mockReturnValueOnce(old.promise);
	render(Panel, { props: { target: { kind: 'login' } } });
	await vi.advanceTimersByTimeAsync(0);
	checkNow();
	api.status.mockRejectedValueOnce(new Error('offline'));
	await vi.advanceTimersByTimeAsync(5000);
	expect(api.status.mock.calls[0]![0].aborted).toBe(true);
	expect(screen.getByText(/Не удалось проверить подключение/)).toBeVisible();
	expect(screen.getByText('000–752')).toBeVisible();
	old.resolve({ kind: 'signed_in' });
	await vi.advanceTimersByTimeAsync(2000);
	expect(screen.queryByText('Телефон подключён')).toBeNull();
	expect(screen.queryByText(/Не удалось проверить подключение/)).toBeNull();
	expect(api.revokeTicket).not.toHaveBeenCalled();
});

it('при ограничении частоты прекращает опрос до указанного срока', async () => {
	vi.useFakeTimers();
	api.status.mockRejectedValueOnce(
		new ApiError(429, 'too_many_attempts', '', {
			code: 'too_many_attempts',
			message: '',
			fields: [],
			diagnostics: [],
			retry_after_secs: 20,
			current_version: null,
			permission: null
		})
	);
	render(Panel, { props: { target: { kind: 'login' } } });
	await vi.advanceTimersByTimeAsync(19_000);
	checkNow();
	expect(api.status).toHaveBeenCalledOnce();
	expect(screen.getByText(/Слишком много попыток/)).toBeVisible();
	expect(screen.queryByText(/Пока ждём/)).toBeNull();
	await vi.advanceTimersByTimeAsync(2000);
	expect(api.status).toHaveBeenCalledTimes(2);
	expect(screen.queryByText(/Слишком много попыток/)).toBeNull();
});

it('предлагает проверку на порту только для снимков и не прерывает съёмку подсказкой', async () => {
	net.status.mockResolvedValue({
		mode: 'host',
		addresses: ['192.168.10.2:8443'],
		port: 8443,
		http: { ip: '192.168.10.2', port: 88, photos_only: true }
	});
	api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: null });
	render(Panel, { props: { target: { kind: 'draft', draft_key: 'secret' } } });
	await screen.findByRole('img', { name: 'QR-код для съёмки' });
	await showHelp();
	expect(screen.queryByText('Не получается ввести код')).toBeNull();
	await clickButton('Страница долго загружается');
	await clickButton('Проверить связь с телефона');
	expect(screen.getByText('http://192.168.10.2:88/capture?check=1')).toBeVisible();
	const report = supportReport('phone').text;
	expect(report).toContain('Съёмка · HTTP · порт 88');
	expect(report).toContain('192.168.10.2:88');
	expect(report).not.toMatch(/secret|capture/);
	expect(document.body.textContent).not.toContain('secret');
	await clickButton('Вернуться к QR-коду');
	api.status.mockResolvedValue({ kind: 'camera', ttl_seconds: 600 });
	checkNow();
	await screen.findByText('Телефон подключён');
	await showHelp();
	await clickButton('Снимок не появился');
	const help = screen.getByRole('dialog');
	expect(help).toHaveTextContent('миниатюр');
	expect(help).toHaveTextContent('Выбрать фото');
	expect(help).toHaveTextContent('Осталось');
	await clickButton('Вернуться к подключению');
	expect(api.createTicket).toHaveBeenCalledOnce();
	expect(api.revokeTicket).not.toHaveBeenCalled();
});

it('не закрывает предпросмотр журнала после восстановления связи', async () => {
	api.status.mockRejectedValueOnce(new Error('offline'));
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	checkNow();
	await screen.findByText(/Не удалось проверить подключение/);
	await clickButton('Журнал для поддержки');
	const preview = await screen.findByRole('textbox', { name: 'Содержимое файла' });
	expect((preview as HTMLTextAreaElement).value).toContain(
		'Не удалось проверить состояние приглашения'
	);
	api.status.mockResolvedValue({ kind: 'signed_in' });
	checkNow();
	await screen.findByText('Телефон подключён');
	expect(preview).toBeVisible();
});

it('при истечении приглашения для съёмки не сообщает, что камера уже открывалась', async () => {
	vi.useFakeTimers();
	api.createTicket.mockResolvedValue({ code, ttl_seconds: 90, pin: null });
	render(Panel, { props: { target: { kind: 'draft', draft_key: 'secret' } } });
	await vi.advanceTimersByTimeAsync(0);
	api.status.mockResolvedValue({ kind: 'closed' });
	vi.setSystemTime(Date.now() + 95_000);
	checkNow();
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByText(/Срок QR-кода истёк/)).toBeVisible();
	expect(screen.queryByText(/Съёмка завершена/)).toBeNull();
});

it('объясняет предупреждение браузера и предлагает проверить загрузку заказов отдельно от входа', async () => {
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	await showHelp();
	await clickButton('Браузер предупреждает об опасности');
	const help = screen.getByRole('dialog');
	expect(help).toHaveTextContent('Не обходите предупреждение');
	expect(help).toHaveTextContent('iPhone');
	expect(help).toHaveTextContent('Android');
	await clickButton('Назад');
	await clickButton('Вошёл, но заказы не открылись');
	expect(help).toHaveTextContent('обновите страницу заказов');
	expect(api.createTicket).toHaveBeenCalledOnce();
	expect(api.revokeTicket).not.toHaveBeenCalled();
});

it('по кнопке «Назад» возвращается на один шаг проверки, закрытие помощи оставляет прежний QR', async () => {
	render(Panel, { props: { target: { kind: 'login' } } });
	await screen.findByText('000–752');
	await showHelp();
	await clickButton('Страница долго загружается');
	await clickButton('Проверить связь с телефона');
	await clickButton('Не открылась');
	await clickButton('Назад');
	expect(screen.getByRole('heading', { name: 'Проверить связь с телефона' })).toBeVisible();
	await clickButton('Назад');
	expect(screen.getByRole('heading', { name: 'Страница долго загружается' })).toBeVisible();
	await clickButton('Назад');
	expect(screen.getByRole('heading', { name: 'Что сейчас на телефоне?' })).toBeVisible();
	await userEvent.keyboard('{Escape}');
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	expect(screen.getByText('000–752')).toBeVisible();
	expect(api.revokeTicket).not.toHaveBeenCalled();
});

it.each([null, { ip: '192.168.10.2', port: 8080, photos_only: true }])(
	'до выбора одной из нескольких сетей не выдаёт приглашение для входа (HTTP %j)',
	async (http) => {
		net.status.mockResolvedValue({
			mode: 'host',
			addresses: ['192.168.10.2:8443', '10.0.0.1:8443'],
			port: 8443,
			http
		});
		render(Panel, { props: { target: { kind: 'login' } } });
		const show = await screen.findByRole('button', { name: 'Показать QR-код' });
		expect(show).toBeDisabled();
		expect(screen.getByText(/У компьютера несколько сетей/)).toBeVisible();
		expect(screen.getByText(/IP-адрес.*этого компьютера/)).toBeVisible();
		await clickButton('Где посмотреть IP-адрес телефона?');
		expect(screen.getByText(/На Android/)).toBeVisible();
		expect(screen.getByText(/На iPhone/)).toBeVisible();
		expect(screen.queryByRole('img')).toBeNull();
		expect(screen.queryByText(/Осталось|Срок QR-кода истёк/)).toBeNull();
		await userEvent.click(screen.getByRole('radio', { name: '10.0.0.1:8443' }));
		expect(show).toBeEnabled();
		expect(api.createTicket).not.toHaveBeenCalled();
		await userEvent.click(show);
		await screen.findByRole('img', { name: 'QR-код для входа' });
		expect(screen.getByText('https://10.0.0.1:8443')).toBeVisible();
		expect(screen.queryByRole('radio')).toBeNull();
		expect(screen.queryByRole('combobox')).toBeNull();
		expect(api.createTicket).toHaveBeenCalledOnce();
	}
);

it('после исчезновения выбранного адреса просит подтвердить даже единственный оставшийся', async () => {
	const network = { mode: 'host', port: 8443, addresses: ['192.168.0.1:8443', '10.0.0.2:8443'] };
	net.status.mockResolvedValueOnce(network).mockResolvedValue({
		...network,
		addresses: ['10.0.0.2:8443']
	});
	render(Panel, { props: { target: { kind: 'login' } } });
	await userEvent.click(await screen.findByRole('radio', { name: '192.168.0.1:8443' }));
	await clickButton('Показать QR-код');
	expect(api.createTicket).not.toHaveBeenCalled();
	expect(await screen.findByText(/Выбранный адрес больше недоступен/)).toBeVisible();
	expect(screen.getByText('10.0.0.2:8443')).toBeVisible();
	expect(screen.queryByRole('img')).toBeNull();
	await clickButton('Показать QR-код');
	expect(await screen.findByRole('img', { name: 'QR-код для входа' })).toBeVisible();
	expect(screen.getByText('https://10.0.0.2:8443')).toBeVisible();
	expect(api.createTicket).toHaveBeenCalledOnce();
});

it('перед съёмкой заново предлагает выбор, если выбранный адрес исчез', async () => {
	const network = { mode: 'host', port: 8443, addresses: ['192.168.0.1:8443', '10.0.0.2:8443'] };
	net.status.mockResolvedValueOnce(network).mockResolvedValue({
		...network,
		addresses: ['192.168.0.1:8443', '10.0.0.3:8443']
	});
	render(Panel, { props: { target: { kind: 'order', order_id: 12 } } });
	await userEvent.click(await screen.findByRole('radio', { name: '10.0.0.2:8443' }));
	await clickButton('Показать QR-код');
	expect(await screen.findByRole('radio', { name: '10.0.0.3:8443' })).not.toBeChecked();
	expect(screen.getByText(/Выбранный адрес больше недоступен/)).toBeVisible();
	expect(screen.getByRole('button', { name: 'Показать QR-код' })).toBeDisabled();
	expect(api.createTicket).not.toHaveBeenCalled();
	await userEvent.click(screen.getByRole('radio', { name: '10.0.0.3:8443' }));
	await clickButton('Показать QR-код');
	expect(await screen.findByRole('img', { name: 'QR-код для съёмки' })).toBeVisible();
	expect(api.createTicket).toHaveBeenCalledOnce();
});

it('после потери адреса различает HTTP и HTTPS одного компьютера даже со стандартными портами', async () => {
	net.status
		.mockResolvedValueOnce({
			mode: 'host',
			port: 443,
			addresses: ['192.168.0.1:443', '10.0.0.2:443']
		})
		.mockResolvedValue({
			mode: 'host',
			port: 443,
			addresses: ['192.168.0.1:443'],
			http: { ip: '192.168.0.1', port: 80, photos_only: true }
		});
	render(Panel, { props: { target: { kind: 'order', order_id: 12 } } });
	await userEvent.click(await screen.findByRole('radio', { name: '10.0.0.2' }));
	await clickButton('Показать QR-код');
	expect(await screen.findByRole('radio', { name: 'http://192.168.0.1' })).not.toBeChecked();
	await userEvent.click(screen.getByRole('radio', { name: 'https://192.168.0.1' }));
	await clickButton('Показать QR-код');
	expect(await screen.findByRole('img', { name: 'QR-код для съёмки' })).toBeVisible();
	expect(screen.getByText('https://192.168.0.1')).toBeVisible();
	expect(screen.queryByText(/без шифрования/)).toBeNull();
});

it.each([
	[
		new ApiError(503, 'unavailable', 'Закройте одно из открытых окон', null),
		'Закройте одно из открытых окон'
	],
	[
		new ApiError(0, 'network', 'Не удалось выполнить запрос', null),
		'Не удалось получить QR-код. Проверьте подключение к мастерской.'
	]
] as const)(
	'показывает причину отказа сервера при выдаче QR или совет при обрыве связи (%s)',
	async (error, message) => {
		api.createTicket.mockRejectedValue(error);
		render(Panel, { props: { target: { kind: 'login' } } });
		expect(await screen.findByText(message)).toBeVisible();
	}
);
