import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { getToken, setToken, clearToken } from '#lib/api/session.js';
import Page from './+page.svelte';

const { openCamera, upload } = vi.hoisted(() => ({ openCamera: vi.fn(), upload: vi.fn() }));
vi.mock('#lib/api/mobile.js', () => ({ openCamera }));
vi.mock('#lib/api/attachments.js', () => ({ uploadMobilePhoto: upload }));

const code = 'a0'.repeat(32);
const photo = new File(['image'], 'photo.jpg', { type: 'image/jpeg' });
const cameraButton = () => screen.getByRole('button', { name: /Снять/ });
const choose = () =>
	fireEvent.change(screen.getByLabelText('Файл снимка'), { target: { files: [photo] } });

beforeEach(() => {
	history.replaceState(null, '', '/capture#' + code);
	openCamera.mockReset().mockResolvedValue({ token: 'camera', ttl_seconds: 600 });
	upload.mockReset().mockResolvedValue(undefined);
});

afterEach(() => {
	cleanup();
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
		expect(getUserMedia).toHaveBeenCalledWith({
			video: expect.objectContaining({ facingMode: { ideal: 'environment' } }),
			audio: false
		});
		await fireEvent.click(screen.getByRole('button', { name: 'Готово' }));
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
	await vi.advanceTimersByTimeAsync(0);
	expect(cameraButton()).toBeEnabled();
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
