import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { Attachment } from '$api/Attachment';
import type { ChecklistPhoto } from '$api/ChecklistPhoto';
import { createDraftMedia } from '#lib/orders/photos.svelte.js';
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
	const { container, unmount } = show();
	const input = container.querySelector<HTMLInputElement>('input[type="file"]')!;
	await userEvent.upload(input, new File(['x'], '2.png', { type: 'image/png' }));
	return { show, unmount, onchange, finish: () => upload.resolve(photo(2)) };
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
