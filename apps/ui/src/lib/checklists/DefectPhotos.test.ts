import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { Attachment } from '$api/Attachment';
import type { ChecklistPhoto } from '$api/ChecklistPhoto';
import { layers } from '#lib/design/layers.svelte.js';
import { display } from '#lib/design/prefs.svelte.js';
import { createDraftMedia } from '#lib/orders/photos.svelte.js';
import { fakeDesktop, leaveDesktop } from '#lib/platform/fake-desktop.js';
import DefectPhotos from './DefectPhotos.svelte';

vi.mock('#lib/api/attachments.js', async (original) => ({
	...(await original<typeof import('#lib/api/attachments.js')>()),
	attachmentUrl: async (id: number) => 'blob:photo-' + id
}));

function photo(id: number): Attachment {
	return {
		id,
		order_id: null,
		client_id: null,
		stock_item_id: null,
		kind: 'photo',
		name: id + '.png',
		caption: '',
		content_type: 'image/png',
		size: 10,
		width: 400,
		height: 300,
		legacy: false,
		missing: false,
		created_at: '2026-11-17T10:00:00'
	};
}

const first = { attachment_id: 1, description: 'Скол слева', x: 0, y: 0, width: 0.3, height: 0.6 };

it('в узком окне программы без видеопотока выбор файла открывает только «Загрузить фото»', async () => {
	fakeDesktop();
	const narrow = vi.spyOn(display, 'phone', 'get').mockReturnValue(true);
	const picker = vi.spyOn(HTMLInputElement.prototype, 'click');
	try {
		const media = createDraftMedia('draft', {
			list: async () => [],
			upload: async () => photo(2),
			caption: vi.fn(),
			remove: vi.fn()
		});
		await media.idle();
		const { container } = render(
			DefectPhotos,
			{ photos: [], media, readonly: false, onchange: vi.fn() },
			{ wrapper: Tooltip.Provider }
		);
		await userEvent.click(screen.getByRole('button', { name: 'Снять камерой' }));
		expect(picker).not.toHaveBeenCalled();
		expect(await screen.findByRole('alert')).toHaveTextContent(/Камера недоступна.*MyWork/);
		const camera = within(screen.getByRole('dialog', { name: 'Камера' }));
		expect(camera.queryByRole('button', { name: 'Снять' })).toBeNull();
		await userEvent.click(camera.getByRole('button', { name: 'Закрыть' }));
		await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Камера' })).toBeNull());
		expect(picker).not.toHaveBeenCalled();
		await userEvent.click(screen.getByRole('button', { name: 'Снять камерой' }));
		const reopened = within(await screen.findByRole('dialog', { name: 'Камера' }));
		await userEvent.click(reopened.getByRole('button', { name: 'Загрузить фото' }));
		expect(picker).toHaveBeenCalledOnce();
		await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Камера' })).toBeNull());
		const input = container.querySelector<HTMLInputElement>('input[type="file"]')!;
		expect(input).not.toHaveAttribute('capture');
		await fireEvent.change(input, {
			target: { files: [new File(['x'], '2.png', { type: 'image/png' })] }
		});
		expect(await screen.findByAltText('Исходный снимок')).toHaveAttribute('src', 'blob:photo-2');
	} finally {
		picker.mockRestore();
		narrow.mockRestore();
		leaveDesktop();
	}
});

async function startUpload() {
	const upload = Promise.withResolvers<Attachment>();
	const media = createDraftMedia('draft', {
		list: async () => [photo(1)],
		upload: () => upload.promise,
		caption: vi.fn(),
		remove: vi.fn()
	});
	await media.idle();
	const onchange = vi.fn<(next: ChecklistPhoto[]) => void>();
	const show = () =>
		render(
			DefectPhotos,
			{ photos: [first], media, readonly: false, onchange },
			{ wrapper: Tooltip.Provider }
		);
	const { container, unmount, rerender } = show();
	const input = container.querySelector<HTMLInputElement>('input[type="file"]')!;
	await userEvent.upload(input, new File(['x'], '2.png', { type: 'image/png' }));
	return { show, unmount, rerender, media, onchange, finish: () => upload.resolve(photo(2)) };
}

it('пока загружается снимок, правка первого фрагмента не подменяет новый снимок', async () => {
	const { finish, onchange } = await startUpload();
	await userEvent.click(screen.getByLabelText('Изменить фрагмент 1'));
	finish();
	const image = await screen.findByAltText('Исходный снимок');
	expect(image).toHaveAttribute('src', 'blob:photo-2');
	await fireEvent.load(image);
	await fireEvent.input(screen.getByLabelText(/Описание дефекта/), {
		target: { value: 'Скол справа' }
	});
	await fireEvent.click(screen.getByRole('button', { name: 'Применить' }));
	expect(onchange).toHaveBeenCalledWith([
		first,
		{ attachment_id: 2, description: 'Скол справа', x: 0, y: 0, width: 1, height: 1 }
	]);
});

it('после ухода с шага загруженный снимок доступен в галерее и не меняет чек-лист сам', async () => {
	const { finish, unmount, show, onchange } = await startUpload();
	unmount();
	show();
	finish();
	const next = await screen.findByLabelText('Добавить фото 2');
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(onchange).not.toHaveBeenCalled();
	await fireEvent.click(next);
	expect(await screen.findByAltText('Исходный снимок')).toHaveAttribute('src', 'blob:photo-2');
});

it('дожидается галереи и не открывает снимок из другого заказа по оставшейся ссылке', async () => {
	const list = Promise.withResolvers<Attachment[]>();
	const media = createDraftMedia('draft', {
		list: () => list.promise,
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
	const other = { ...first, attachment_id: 2, description: 'Царапина' };
	const onchange = vi.fn();
	render(
		DefectPhotos,
		{ photos: [first, other], media, readonly: false, onchange },
		{ wrapper: Tooltip.Provider }
	);
	await waitFor(() => expect(screen.getByText('1. Скол слева')).toBeVisible());
	expect(screen.getByLabelText('Изменить фрагмент 1')).toBeDisabled();
	list.resolve([photo(1)]);
	expect(await screen.findByAltText('Скол слева')).toHaveAttribute('src', 'blob:photo-1');
	expect(screen.getByLabelText('Изменить фрагмент 1')).toBeEnabled();
	expect(screen.queryByAltText('Царапина')).toBeNull();
	expect(screen.getByLabelText('Изменить фрагмент 2')).toBeDisabled();
	await userEvent.click(screen.getByLabelText('Убрать фрагмент 2'));
	expect(onchange).toHaveBeenCalledWith([first]);
});

it('после перехода к просмотру нельзя менять подпись через ранее открытое кадрирование', async () => {
	const { rerender, finish, onchange } = await startUpload();
	finish();
	const image = await screen.findByAltText('Исходный снимок');
	await fireEvent.load(image);
	await fireEvent.input(screen.getByLabelText(/Описание дефекта/), {
		target: { value: 'Скол справа' }
	});
	await rerender({ readonly: true });
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(screen.queryByLabelText('Изменить фрагмент 1')).toBeNull();
	await rerender({ readonly: false });
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(onchange).not.toHaveBeenCalled();
});

it('при смене черновика не открывает кадрирование для запоздалой загрузки из предыдущего', async () => {
	const { rerender, media, finish, onchange } = await startUpload();
	const next = createDraftMedia('other', {
		list: async () => [photo(3)],
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
	await next.idle();
	await rerender({ media: next, photos: [] });
	finish();
	await media.idle();
	await waitFor(() => expect(screen.getByRole('button', { name: 'Снять камерой' })).toBeEnabled());
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(screen.getByAltText('3.png')).toBeVisible();
	expect(onchange).not.toHaveBeenCalled();
});

it('поздняя загрузка не открывает кадрирование поверх подтверждения закрытия чек-листа', async () => {
	const { media, finish, onchange } = await startUpload();
	const close = layers.open('modal', () => {});
	try {
		finish();
		await media.idle();
		await waitFor(() => expect(screen.getByLabelText('Добавить фото 2')).toBeEnabled());
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(onchange).not.toHaveBeenCalled();
	} finally {
		close();
	}
	await userEvent.click(screen.getByLabelText('Добавить фото 2'));
	expect(await screen.findByAltText('Исходный снимок')).toHaveAttribute('src', 'blob:photo-2');
});

it('в режиме просмотра можно обновить галерею, если фото добавили с другого места', async () => {
	let available: Attachment[] = [];
	const media = createDraftMedia('draft', {
		list: async () => available,
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
	await media.idle();
	render(
		DefectPhotos,
		{ photos: [first], media, readonly: true, onchange: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.getByText('1. Скол слева')).toBeVisible();
	available = [photo(1)];
	await userEvent.click(screen.getByRole('button', { name: 'Обновить фото' }));
	expect(await screen.findByAltText('Скол слева')).toHaveAttribute('src', 'blob:photo-1');
	expect(screen.queryByRole('alert')).toBeNull();
	expect(screen.queryByRole('button')).toBeNull();
});
