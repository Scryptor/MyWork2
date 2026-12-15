import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import type { Attachment } from '$api/Attachment';
import { display } from '#lib/design/prefs.svelte.js';
import IntakePhotos from '#lib/intake/IntakePhotos.svelte';
import {
	createDraftMedia,
	createOrderMedia,
	createStockMedia,
	type MediaApi
} from './photos.svelte.js';
import OrderPhotos from './OrderPhotos.svelte';

const { listeners } = vi.hoisted(() => ({ listeners: new Set<() => void>() }));
vi.mock('#lib/api/order-events.js', () => ({
	watchListChanges(topic: string, refresh: () => void) {
		expect(topic).toBe('photo');
		listeners.add(refresh);
		return () => listeners.delete(refresh);
	}
}));
vi.mock('#lib/mobile/MobileTicketPanel.svelte', () => import('./TicketPanel.test-helper.svelte'));

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
afterEach(() => {
	cleanup();
	vi.restoreAllMocks();
	expect(listeners.size).toBe(0);
});

function api(): MediaApi<number | string> {
	return { list: vi.fn(async () => []), upload: vi.fn(), caption: vi.fn(), remove: vi.fn() };
}
const phone = 'Снять телефоном';
const shot: Attachment = {
	id: 123,
	order_id: 22,
	client_id: null,
	stock_item_id: null,
	kind: 'photo',
	name: 'image.png',
	caption: '',
	content_type: 'image/png',
	size: 1,
	width: 1,
	height: 1,
	legacy: false,
	missing: true,
	created_at: '2026-11-17T10:00:00'
};

it.each(['drop', 'paste'])(
	'свёрнутый раздел фото принимает %s и показывает загрузку',
	async (type) => {
		const pending = Promise.withResolvers<Attachment>();
		const media = createOrderMedia(22, { ...api(), upload: () => pending.promise });
		await media.idle();
		render(OrderPhotos, { media, panel: true }, { wrapper: Tooltip.Provider });
		const toggle = screen.getByRole('button', { name: 'Фото' });
		expect(toggle).toHaveAttribute('aria-expanded', 'false');
		expect(screen.queryByRole('button', { name: 'Добавить фото' })).toBeNull();
		const file = new File(['x'], 'image.png', { type: 'image/png' });
		const event = new Event(type, { bubbles: true, cancelable: true });
		Object.defineProperty(event, type === 'drop' ? 'dataTransfer' : 'clipboardData', {
			value: { files: [file], types: ['Files'] }
		});
		(type === 'drop' ? toggle : document.body).dispatchEvent(event);
		expect(event.defaultPrevented).toBe(true);
		expect(await screen.findByRole('status')).toHaveTextContent('Загружаю…');
		expect(toggle).toHaveAttribute('aria-expanded', 'true');
		pending.resolve(shot);
		await media.idle();
		expect(await screen.findByRole('button', { name: 'Открыть фото: image.png' })).toBeVisible();
		await userEvent.click(toggle);
		expect(screen.queryByRole('group', { name: 'Фото' })).toBeNull();
		await userEvent.click(toggle);
		expect(screen.getByRole('group', { name: 'Фото' })).toBeVisible();
	}
);

it('ошибка чтения фото открывает раздел с повторной попыткой без права добавления', async () => {
	const media = createOrderMedia(23, { ...api(), list: vi.fn().mockRejectedValue(new Error()) });
	render(OrderPhotos, { media, panel: true, readonly: true }, { wrapper: Tooltip.Provider });
	expect(await screen.findByRole('alert')).toBeVisible();
	expect(screen.getByRole('button', { name: 'Фото' })).toHaveAttribute('aria-expanded', 'true');
	expect(screen.queryByRole('button', { name: 'Добавить фото' })).toBeNull();
});

async function menuItems() {
	screen.getByRole('button', { name: 'Добавить фото' }).focus();
	await userEvent.keyboard('{Enter}');
	return screen.findAllByRole('menuitem', { hidden: true });
}

it('приём без видеопотока открывает системную камеру и проверяет блокировку после съёмки', async () => {
	vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Linux; Android 13) Mobile');
	const upload = vi.fn(async () => ({ ...shot, order_id: null }));
	const media = createDraftMedia('draft-key', { ...api(), upload });
	const { rerender } = render(IntakePhotos, { media }, { wrapper: Tooltip.Provider });
	const input = screen.getByLabelText('Снимок с камеры');
	const opened = vi.fn();
	input.addEventListener('click', opened);
	const take = screen.getByRole('button', { name: 'Снять камерой' });
	await userEvent.click(take);
	expect(opened).toHaveBeenCalledOnce();
	const photo = new File(['x'], 'image.png', { type: 'image/png' });
	await fireEvent.change(input, { target: { files: [photo] } });
	expect(await screen.findByRole('button', { name: 'Открыть фото: image.png' })).toBeVisible();
	expect(upload).toHaveBeenCalledWith('draft-key', photo);
	await userEvent.click(take);
	await rerender({ media, locked: true });
	await fireEvent.change(input, { target: { files: [photo] } });
	await media.idle();
	expect(upload).toHaveBeenCalledOnce();
});

it('в заказе без видеопотока открывает системную камеру из меню и добавляет снимок', async () => {
	vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (iPhone) Mobile');
	const upload = vi.fn(async () => shot);
	const media = createOrderMedia(22, { ...api(), upload });
	render(OrderPhotos, { media }, { wrapper: Tooltip.Provider });
	const input = screen.getByLabelText('Снимок с камеры');
	const opened = vi.fn();
	input.addEventListener('click', opened);
	const item = (await menuItems()).find((item) => item.textContent?.trim() === 'Снять камерой');
	item!.focus();
	await userEvent.keyboard('{Enter}');
	expect(opened).toHaveBeenCalledOnce();
	const photo = new File(['x'], 'image.png', { type: 'image/png' });
	await fireEvent.change(input, { target: { files: [photo] } });
	expect(await screen.findByRole('button', { name: 'Открыть фото: image.png' })).toBeVisible();
	expect(upload).toHaveBeenCalledWith(22, photo);
});

it('черновик запоминается сразу при открытии QR, после закрытия перечитываются его фото', async () => {
	const files = api();
	const media = createDraftMedia('draft-key', files);
	const keep = vi.fn();
	const { rerender } = render(IntakePhotos, { media, onadd: keep }, { wrapper: Tooltip.Provider });
	await userEvent.click(screen.getByRole('button', { name: phone }));
	const dialog = await screen.findByRole('dialog', { name: phone });
	expect(dialog).toHaveTextContent('"draft_key":"draft-key"');
	expect(keep).toHaveBeenCalledOnce();
	expect(files.list).toHaveBeenCalledTimes(1);
	for (const refresh of listeners) refresh();
	expect(files.list).toHaveBeenCalledTimes(2);
	await userEvent.click(screen.getByRole('button', { name: 'Готово' }));
	await waitFor(() => expect(files.list).toHaveBeenCalledTimes(3));
	expect(files.list).toHaveBeenLastCalledWith('draft-key');
	await rerender({ media, locked: true });
	expect(screen.getByRole('button', { name: phone })).toBeDisabled();
	expect(listeners.size).toBe(0);
});

it('смена заказа закрывает QR, на складе и при чтении подключить телефон нельзя', async () => {
	const media = createOrderMedia(19, api());
	const { rerender } = render(OrderPhotos, { media }, { wrapper: Tooltip.Provider });
	const item = (await menuItems()).find((item) => item.textContent?.trim() === phone);
	expect(item).toBeDefined();
	item!.focus();
	await userEvent.keyboard('{Enter}');
	expect(await screen.findByRole('dialog', { name: phone })).toHaveTextContent('"order_id":19');
	await rerender({ media: createOrderMedia(20, api()) });
	await waitFor(() => expect(screen.queryByRole('dialog', { name: phone })).toBeNull());
	await rerender({ media, readonly: true });
	expect(screen.queryByRole('button', { name: 'Добавить фото' })).toBeNull();
	await rerender({ media: createStockMedia(19, api()), max: 3, readonly: false });
	const items = (await menuItems()).map((item) => item.textContent?.trim());
	expect(items).toContain('Снять камерой');
	expect(items).not.toContain(phone);
	expect(listeners.size).toBe(0);
});

it('на самом телефоне доступны своя камера и файлы без приглашения сканировать свой экран', async () => {
	const mobile = vi.spyOn(display, 'phone', 'get').mockReturnValue(true);
	try {
		const form = render(
			IntakePhotos,
			{ media: createDraftMedia('draft-key', api()) },
			{ wrapper: Tooltip.Provider }
		);
		expect(screen.getByRole('button', { name: 'Снять камерой' })).toBeVisible();
		expect(screen.queryByRole('button', { name: phone })).toBeNull();
		form.unmount();
		render(OrderPhotos, { media: createOrderMedia(22, api()) }, { wrapper: Tooltip.Provider });
		const items = (await menuItems()).map((item) => item.textContent?.trim());
		expect(items).toEqual(['Снять камерой', 'Выбрать файлы']);
	} finally {
		mobile.mockRestore();
	}
});
