import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { ru } from '#lib/i18n/ru.js';
import CameraDialog from './CameraDialog.svelte';

vi.mock('#lib/support/journal.js', () => ({ beginFailure: () => vi.fn() }));
const getUserMedia = vi.fn();
const enumerateDevices = vi.fn();
const busy = new DOMException('busy', 'NotReadableError');
const cameras = [
	{ kind: 'videoinput', deviceId: 'one', label: 'Первая' },
	{ kind: 'videoinput', deviceId: 'two', label: 'Вторая' },
	{ kind: 'videoinput', deviceId: '', label: 'Без доступа' },
	{ kind: 'audioinput', deviceId: 'mic', label: 'Звук' }
];
const stop = vi.fn();
const active = {
	getTracks: () => [{ stop }],
	getVideoTracks: () => [{ getSettings: () => ({ deviceId: 'one' }) }]
};
beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
beforeEach(() => {
	vi.resetAllMocks();
	vi.stubGlobal('navigator', {
		userAgent: navigator.userAgent,
		platform: navigator.platform,
		mediaDevices: { getUserMedia, enumerateDevices }
	});
	enumerateDevices.mockResolvedValue(cameras);
});
afterEach(() => vi.unstubAllGlobals());

function show() {
	return render(
		CameraDialog,
		{ open: true, max: 4, oncapture: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
}
async function choose(index: number) {
	const box = screen.getByRole('combobox', { name: 'Камера' });
	box.focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	expect(options.map((o) => o.textContent?.trim())).toEqual(['Первая', 'Вторая']);
	await userEvent.click(options[index]!);
}
it('после сбоя запуска можно выбрать первую камеру, при отказе второй выбор остаётся', async () => {
	getUserMedia
		.mockRejectedValueOnce(busy)
		.mockResolvedValueOnce(active)
		.mockRejectedValueOnce(busy);
	show();
	expect(await screen.findByRole('alert')).toHaveTextContent(ru.camera.failed);
	await choose(0);
	await waitFor(() =>
		expect(getUserMedia).toHaveBeenNthCalledWith(
			2,
			expect.objectContaining({ video: expect.objectContaining({ deviceId: { exact: 'one' } }) })
		)
	);
	expect(screen.queryByRole('alert')).toBeNull();
	await choose(1);
	expect(await screen.findByRole('alert')).toHaveTextContent(ru.camera.failed);
	expect(screen.getByRole('combobox', { name: 'Камера' })).toHaveTextContent('Вторая');
	expect(stop).toHaveBeenCalledOnce();
});
it('после отказа в доступе не запрашивает список камер', async () => {
	getUserMedia.mockRejectedValueOnce(new DOMException('denied', 'NotAllowedError'));
	show();
	expect(await screen.findByRole('alert')).toHaveTextContent(ru.camera.denied);
	expect(enumerateDevices).not.toHaveBeenCalled();
});
it('сбой получения списка не мешает работающей камере', async () => {
	getUserMedia.mockResolvedValueOnce(active);
	enumerateDevices.mockRejectedValueOnce(new Error());
	show();
	await waitFor(() => expect(enumerateDevices).toHaveBeenCalledOnce());
	expect(screen.queryByRole('alert')).toBeNull();
	expect(screen.getByRole('button', { name: 'Снять' })).toBeVisible();
});
