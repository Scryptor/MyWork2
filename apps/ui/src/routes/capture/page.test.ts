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
const heic = new File(['heic'], 'IMG_0301.HEIC', { type: 'image/heic' });
const last = new File(['last'], 'последнее.jpg', { type: 'image/jpeg' });
const choose = (files = [photo]) =>
	fireEvent.change(screen.getByLabelText('Файл снимка'), { target: { files } });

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

it('отправляет выбранные фото по порядку и даёт выбрать ту же серию снова', async () => {
	const first = Promise.withResolvers<void>();
	upload.mockReturnValueOnce(first.promise);
	render(Page, {}, { wrapper: Tooltip.Provider });
	const gallery = await screen.findByRole('button', { name: 'Выбрать фото' });
	const picker = screen.getByLabelText('Файл снимка') as HTMLInputElement;
	await userEvent.upload(picker, [heic, photo]);
	expect(picker.value).toBe('');
	expect(upload).toHaveBeenCalledExactlyOnceWith('camera', heic);
	expect(gallery).toBeDisabled();
	expect(screen.getByText(/Отправляем фото 1 из 2/)).toBeVisible();
	first.resolve();
	await screen.findByText('Отправлено фото: 2 из 10');
	expect(upload).toHaveBeenNthCalledWith(2, 'camera', photo);
	await userEvent.upload(picker, [heic, photo]);
	await screen.findByText('Отправлено фото: 4 из 10');
});

it('показывает имя повреждённого файла и продолжает со следующим фото', async () => {
	upload
		.mockResolvedValueOnce(undefined)
		.mockRejectedValueOnce(new ApiError(422, 'validation', 'Не удалось прочитать картинку', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Выбрать фото' });
	await choose([photo, heic, last]);
	await screen.findByText('Отправлено фото: 2 из 10');
	expect(screen.getByRole('alert')).toHaveTextContent(heic.name);
	expect(screen.getByRole('alert')).toHaveTextContent('Не удалось прочитать картинку');
	expect(upload).toHaveBeenNthCalledWith(3, 'camera', last);
});

it.each([true, false])('после разрыва сохраняет очередь, повтор снимка — %s', async (retry) => {
	upload
		.mockResolvedValueOnce(undefined)
		.mockRejectedValueOnce(new ApiError(0, 'network', '', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Выбрать фото' });
	await choose([photo, heic, last]);
	const button = await screen.findByRole('button', {
		name: retry ? 'Повторить отправку' : 'Пропустить фото'
	});
	expect(screen.getByRole('alert')).toHaveTextContent(heic.name);
	expect(upload).toHaveBeenCalledTimes(2);
	await fireEvent.click(button);
	await screen.findByText(`Отправлено фото: ${retry ? 3 : 2} из 10`);
	expect(upload.mock.calls.map(([, f]) => f.name)).toEqual(
		[photo, heic, ...(retry ? [heic] : []), last].map((f) => f.name)
	);
});

it.each([new TypeError('Load failed'), new DOMException('Aborted', 'AbortError')])(
	'оставляет снимок для повтора при обрыве ответа с ошибкой $name',
	async (error) => {
		upload.mockRejectedValueOnce(error);
		render(Page, {}, { wrapper: Tooltip.Provider });
		await screen.findByRole('button', { name: 'Выбрать фото' });
		await choose([heic, last]);
		const retry = await screen.findByRole('button', { name: 'Повторить отправку' });
		expect(upload).toHaveBeenCalledExactlyOnceWith('camera', heic);
		await fireEvent.click(retry);
		await screen.findByText('Отправлено фото: 2 из 10');
		expect(upload).toHaveBeenNthCalledWith(2, 'camera', heic);
		expect(upload).toHaveBeenNthCalledWith(3, 'camera', last);
	}
);

it('оставляет последнее место для исправного снимка после повреждённого файла', async () => {
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Выбрать фото' });
	await choose(Array<File>(9).fill(photo));
	await screen.findByText('Отправлено фото: 9 из 10');
	upload.mockRejectedValueOnce(
		new ApiError(422, 'validation', 'Не удалось прочитать картинку', null)
	);
	await choose([heic, last]);
	await screen.findByText('Отправлено фото: 10 из 10');
	expect(upload).toHaveBeenLastCalledWith('camera', last);
	expect(screen.getByRole('alert')).toHaveTextContent(heic.name);
	expect(screen.queryByText(/Не отправлено из-за лимита/)).toBeNull();
	expect(screen.getByText('Отправка завершена. Можно закрыть эту страницу.')).toBeVisible();
});

it('считает оставшиеся места и предупреждает о лишних фото в конце передачи', async () => {
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	await choose();
	await screen.findByText('Отправлено фото: 1 из 10');
	await choose([...Array<File>(9).fill(heic), last]);
	await screen.findByText('Отправлено фото: 10 из 10');
	expect(upload).toHaveBeenCalledTimes(10);
	expect(upload).toHaveBeenLastCalledWith('camera', heic);
	expect(screen.getByText(/Не отправлено из-за лимита: 1/)).toBeVisible();
	expect(
		screen.getByText(
			'Для остальных снимков откройте заказ на компьютере и отсканируйте новый QR-код.'
		)
	).toBeVisible();
	expect(screen.queryByText('Отправка завершена. Можно закрыть эту страницу.')).toBeNull();
});

it('останавливает очередь при заполнении черновика на компьютере', async () => {
	upload.mockRejectedValueOnce(
		new ApiError(422, 'validation', 'Проверьте данные', {
			code: 'validation',
			message: 'Проверьте данные',
			fields: [{ field: 'file', code: 'too_many', message: 'В черновике уже 10 фото' }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		})
	);
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	await choose([photo, heic, last]);
	expect(await screen.findByRole('alert')).toHaveTextContent('В черновике уже 10 фото');
	expect(screen.getByRole('alert')).toHaveTextContent('Не отправлено из-за лимита: 3');
	expect(upload).toHaveBeenCalledOnce();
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

it('при отзыве посреди серии сообщает число неподтверждённых фото', async () => {
	upload
		.mockResolvedValueOnce(undefined)
		.mockRejectedValueOnce(new ApiError(401, 'unauthenticated', 'Закрыто', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	await choose([photo, heic, last]);
	await screen.findByText(/Отсканируйте новый QR-код/);
	expect(screen.getByText('Отправлено фото: 1 из 10')).toBeVisible();
	expect(screen.getByRole('alert')).toHaveTextContent(
		'Не подтверждена отправка фото: 2. Проверьте снимки на компьютере'
	);
	expect(upload).toHaveBeenCalledTimes(2);
});

it('по истечении срока учитывает зависший запрос и сохраняет число после pagehide', async () => {
	vi.useFakeTimers();
	const pending = Promise.withResolvers<void>();
	upload.mockResolvedValueOnce(undefined).mockReturnValueOnce(pending.promise);
	render(Page, {}, { wrapper: Tooltip.Provider });
	await vi.waitFor(() => expect(cameraButton()).toBeEnabled());
	await choose([photo, heic, last]);
	await vi.waitFor(() => expect(upload).toHaveBeenCalledTimes(2));
	vi.setSystemTime(Date.now() + 601_000);
	document.dispatchEvent(new Event('visibilitychange'));
	await tick();
	expect(screen.getByRole('alert')).toHaveTextContent('Не подтверждена отправка фото: 2');
	window.dispatchEvent(new Event('pagehide'));
	await tick();
	expect(screen.getByRole('alert')).toHaveTextContent('Не подтверждена отправка фото: 2');
	pending.resolve();
	await tick();
	expect(upload).toHaveBeenCalledTimes(2);
	expect(screen.getByText('Отправлено фото: 1 из 10')).toBeVisible();
});

it('при занятом сервере показывает его причину и отправляет тот же снимок повторно', async () => {
	const reason = 'Уже загружаются другие снимки. Повторите через несколько секунд';
	upload.mockRejectedValueOnce(new ApiError(503, 'unavailable', reason, null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Снять фото' });
	await choose([heic, last]);
	expect(await screen.findByRole('alert')).toHaveTextContent(reason);
	expect(screen.queryByText(/Нет ответа от сервера/)).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить отправку' }));
	await screen.findByText('Отправлено фото: 2 из 10');
	expect(upload).toHaveBeenNthCalledWith(2, 'camera', heic);
	expect(upload).toHaveBeenNthCalledWith(3, 'camera', last);
	expect(screen.queryByText(reason)).toBeNull();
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

it('смена QR во время отправки прерывает очередь и не переносит её в новую форму', async () => {
	const first = Promise.withResolvers<void>();
	upload.mockReturnValueOnce(first.promise);
	openCamera.mockResolvedValueOnce({ token: 'old', ttl_seconds: 600 });
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByRole('button', { name: 'Выбрать фото' });
	await choose([photo, heic, last]);
	scanNext();
	await waitFor(() => expect(openCamera).toHaveBeenLastCalledWith(nextCode));
	first.resolve();
	await screen.findByText('Отправлено фото: 0 из 10');
	await choose([last]);
	await screen.findByText('Отправлено фото: 1 из 10');
	expect(upload.mock.calls).toEqual([
		['old', photo],
		['camera', last]
	]);
});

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
