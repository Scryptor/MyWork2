import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { getToken, setToken, clearToken } from '#lib/api/session.js';
import * as transport from '#lib/mobile/transport.js';
import Page from './+page.svelte';

const { openCamera, upload } = vi.hoisted(() => ({ openCamera: vi.fn(), upload: vi.fn() }));
vi.mock('$app/state', () => ({
	page: {
		get url() {
			return new URL(location.href);
		}
	}
}));
vi.mock('#lib/api/mobile.js', () => ({ openCamera }));
vi.mock('#lib/api/attachments.js', () => ({ uploadMobilePhoto: upload }));

const code = 'a0'.repeat(32);
const photo = new File(['image'], 'photo.jpg', { type: 'image/jpeg' });
const cameraButton = () => screen.getByRole('button', { name: /Снять/ });
const choose = () =>
	fireEvent.change(screen.getByLabelText('Файл снимка'), { target: { files: [photo] } });

beforeEach(() => {
	vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (iPhone) Mobile');
	history.replaceState(null, '', '/capture#' + code);
	openCamera.mockReset().mockResolvedValue({ token: 'camera', ttl_seconds: 600 });
	upload.mockReset().mockResolvedValue(undefined);
});

afterEach(() => {
	cleanup();
	vi.restoreAllMocks();
	vi.useRealTimers();
	clearToken();
	history.replaceState(null, '', '/');
});

it('убирает фрагмент, оставляет сеанс сотрудника и отправляет по одному снимку', async () => {
	setToken('employee', true, 9);
	let finish!: () => void;
	upload.mockReturnValueOnce(new Promise<void>((done) => (finish = done)));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	expect(location.hash).toBe('');
	expect(openCamera).toHaveBeenCalledWith(code);
	await choose();
	expect(upload).toHaveBeenCalledWith('camera', photo);
	expect(cameraButton()).toBeDisabled();
	await choose();
	expect(upload).toHaveBeenCalledOnce();
	finish();
	await screen.findByText('Отправлено фото: 1 из 10');
	await choose();
	await screen.findByText('Отправлено фото: 2 из 10');
	expect(getToken()).toBe('employee');
	expect(document.body.textContent).not.toContain(code);
	expect(localStorage.getItem('mw.session')).not.toContain('camera');
});

it('без кода не запрашивает камеру и предлагает новый QR', async () => {
	history.replaceState(null, '', '/capture');
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByText(/Отсканируйте новый QR-код/);
	expect(openCamera).not.toHaveBeenCalled();
	expect(screen.queryByRole('button', { name: 'Снять фото' })).toBeNull();
});

it('при съёмке по HTTP предупреждает о передаче снимков без шифрования', async () => {
	const plain = vi.spyOn(transport, 'plainNetwork').mockReturnValue(true);
	try {
		render(Page, {}, { wrapper: Tooltip.Provider });
		await screen.findByRole('button', { name: 'Снять фото' });
		expect(screen.getByText(/снимки передаются без шифрования/)).toBeVisible();
	} finally {
		plain.mockRestore();
	}
});

it('без видеопотока открывает системную камеру и отправляет даже повторный выбор того же снимка', async () => {
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	const camera = screen.getByLabelText('Снимок с камеры') as HTMLInputElement;
	expect(camera).toHaveAttribute('accept', 'image/*');
	expect(camera).toHaveAttribute('capture', 'environment');
	expect(screen.getByLabelText('Файл снимка')).not.toHaveAttribute('capture');
	const opened = vi.fn();
	camera.addEventListener('click', opened);
	await fireEvent.click(cameraButton());
	expect(opened).toHaveBeenCalledOnce();
	expect(screen.queryByRole('dialog')).toBeNull();
	await fireEvent.change(camera);
	expect(upload).not.toHaveBeenCalled();
	for (const n of [1, 2]) {
		await fireEvent.click(cameraButton());
		await userEvent.upload(camera, photo);
		await screen.findByText(`Отправлено фото: ${n} из 10`);
		expect(upload).toHaveBeenNthCalledWith(n, 'camera', photo);
		expect(camera.value).toBe('');
	}
});

it('не отправляет снимок, если срок доступа истёк в системной камере', async () => {
	vi.useFakeTimers();
	render(Page, {}, { wrapper: Tooltip.Provider });
	await vi.waitFor(() => expect(cameraButton()).toBeEnabled());
	await fireEvent.click(cameraButton());
	const camera = screen.getByLabelText('Снимок с камеры');
	vi.setSystemTime(Date.now() + 601_000);
	await fireEvent.change(camera, { target: { files: [photo] } });
	expect(upload).not.toHaveBeenCalled();
	expect(screen.getByText(/Отсканируйте новый QR-код/)).toBeVisible();
});

it('предлагает заднюю камеру без микрофона и позволяет выбрать файл при отказе', async () => {
	const getUserMedia = vi.fn().mockRejectedValue(new Error('нет камеры'));
	const original = Object.getOwnPropertyDescriptor(navigator, 'mediaDevices');
	Object.defineProperty(navigator, 'mediaDevices', {
		value: { getUserMedia },
		configurable: true
	});
	try {
		render(Page, {}, { wrapper: Tooltip.Provider });
		await fireEvent.click(await screen.findByRole('button', { name: 'Снять фото' }));
		await screen.findByRole('alert');
		expect(screen.getByRole('button', { name: 'Журнал для поддержки' })).toBeEnabled();
		expect(getUserMedia).toHaveBeenCalledWith({
			video: expect.objectContaining({ facingMode: { ideal: 'environment' } }),
			audio: false
		});
		expect(screen.queryByRole('button', { name: 'Снять' })).toBeNull();
		expect(screen.queryByRole('button', { name: 'Загрузить фото' })).toBeNull();
		await fireEvent.click(screen.getByText('Закрыть'));
		await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Камера' })).toBeNull());
		await choose();
		await screen.findByText('Отправлено фото: 1 из 10');
	} finally {
		if (original) Object.defineProperty(navigator, 'mediaDevices', original);
		else Reflect.deleteProperty(navigator, 'mediaDevices');
	}
});

it('разрешает повтор при сбое сети и закрывает передачу при отзыве', async () => {
	upload
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
		.mockRejectedValueOnce(new ApiError(401, 'unauthenticated', 'Закрыто', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	await choose();
	await fireEvent.click(await screen.findByRole('button', { name: 'Повторить отправку' }));
	await screen.findByText(/Отсканируйте новый QR-код/);
	expect(upload).toHaveBeenNthCalledWith(2, 'camera', photo);
	expect(screen.queryByLabelText('Файл снимка')).toBeNull();
});

it('возврат после истечения срока не продлевает разрешение', async () => {
	vi.useFakeTimers();
	render(Page, {}, { wrapper: Tooltip.Provider });
	await vi.waitFor(() => expect(cameraButton()).toBeEnabled());
	vi.setSystemTime(Date.now() + 601_000);
	document.dispatchEvent(new Event('visibilitychange'));
	await tick();
	expect(screen.queryByLabelText('Файл снимка')).toBeNull();
});

it('после десятого снимка не предлагает новую отправку', async () => {
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	for (let i = 1; i <= 10; i++) {
		await choose();
		await waitFor(() => expect(upload).toHaveBeenCalledTimes(i));
	}
	await screen.findByText('Отправлено фото: 10 из 10');
	expect(screen.queryByLabelText('Файл снимка')).toBeNull();
});

it('на проверочной странице нет обмена QR, камеры, загрузки и данных сотрудника', async () => {
	setToken('employee', true, 9);
	history.replaceState(null, '', '/capture?check=1#' + code);
	render(Page, {}, { wrapper: Tooltip.Provider });
	expect(await screen.findByRole('heading', { name: 'Страница открылась' })).toBeVisible();
	expect(location.hash).toBe('');
	expect(openCamera).not.toHaveBeenCalled();
	expect(upload).not.toHaveBeenCalled();
	expect(screen.queryByLabelText('Файл снимка')).toBeNull();
	expect(screen.queryByRole('button')).toBeNull();
	expect(getToken()).toBe('employee');
});

it('объясняет ограничение попыток открытия камеры и даёт журнал', async () => {
	openCamera.mockRejectedValueOnce(new ApiError(429, 'too_many_attempts', '', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	expect(await screen.findByText(/Слишком много попыток/)).toBeVisible();
	expect(screen.getByRole('button', { name: 'Журнал для поддержки' })).toBeEnabled();
	expect(openCamera).toHaveBeenCalledOnce();
});

const nextCode = 'cd'.repeat(32);
function scanNext() {
	history.replaceState(null, '', '/capture#' + nextCode);
	window.dispatchEvent(new HashChangeEvent('hashchange'));
}

it('при смене QR очищает фрагмент, счётчик и старую камеру до первого снимка в новой форме', async () => {
	openCamera.mockResolvedValueOnce({ token: 'old', ttl_seconds: 600 });
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	const oldInput = screen.getByLabelText('Файл снимка');
	await choose();
	await screen.findByText('Отправлено фото: 1 из 10');
	scanNext();
	expect(location.hash).toBe('');
	await waitFor(() => expect(openCamera).toHaveBeenLastCalledWith(nextCode));
	expect(oldInput).not.toBeInTheDocument();
	await fireEvent.change(oldInput, { target: { files: [photo] } });
	expect(upload).toHaveBeenCalledOnce();
	await screen.findByText('Отправлено фото: 0 из 10');
	await choose();
	expect(upload).toHaveBeenLastCalledWith('camera', photo);
});

it('запоздалое разрешение первой камеры не подменяет второе', async () => {
	const first = Promise.withResolvers<{ token: string; ttl_seconds: number }>();
	openCamera.mockReturnValueOnce(first.promise);
	render(Page, {}, { wrapper: Tooltip.Provider });
	await waitFor(() => expect(openCamera).toHaveBeenCalledWith(code));
	scanNext();
	await screen.findByRole('button', { name: 'Снять фото' });
	first.resolve({ token: 'old', ttl_seconds: 600 });
	await first.promise;
	await choose();
	expect(upload).toHaveBeenCalledExactlyOnceWith('camera', photo);
});

it('если QR сменился во время загрузки модуля, открывает только последнюю камеру', async () => {
	render(Page, {}, { wrapper: Tooltip.Provider });
	scanNext();
	await screen.findByRole('button', { name: 'Снять фото' });
	expect(location.hash).toBe('');
	expect(openCamera).toHaveBeenCalledExactlyOnceWith(nextCode);
});
