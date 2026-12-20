import { fireEvent, render, screen } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { expect, it, vi } from 'vitest';
import type { Attachment } from '$api/Attachment';
import PhotoViewer from './PhotoViewer.svelte';

function photo(id: number, caption = 'До ремонта'): Attachment {
	return {
		id,
		order_id: 7,
		client_id: null,
		stock_item_id: null,
		kind: 'photo',
		name: `p${id}.png`,
		caption,
		content_type: 'image/png',
		size: 10,
		width: 2,
		height: 2,
		legacy: false,
		missing: false,
		created_at: '2026-11-17T10:00:00'
	};
}
const field = () => screen.getByRole('textbox', { name: 'Подпись' });
const enter = () => fireEvent.keyDown(field(), { key: 'Enter' });
const edit = (value: string) => fireEvent.input(field(), { target: { value } });
const text = 'Царапина';
function show(oncaption: (id: number, text: string) => Promise<boolean>) {
	return render(
		PhotoViewer,
		{
			photos: [photo(7), photo(8)],
			index: 0,
			open: true,
			oncaption,
			resolveUrl: async () => 'data:image/gif;base64,R0lGODlhAQABAAAAACw='
		},
		{ wrapper: Tooltip.Provider }
	);
}

it.each([false, true])(
	'после отказа та же подпись отправляется снова, исключение — %s',
	async (throws) => {
		const save = vi.fn(async () => true);
		if (throws) save.mockRejectedValueOnce(new Error('Нет сети'));
		else save.mockResolvedValueOnce(false);
		show(save);
		await edit(text);
		await enter();
		expect(field()).toHaveValue(text);
		await enter();
		expect(save).toHaveBeenCalledTimes(2);
		expect(save).toHaveBeenLastCalledWith(7, text);
	}
);

it('во время запроса вторая отправка не уходит, последующий ввод остаётся', async () => {
	const pending = Promise.withResolvers<boolean>();
	const save = vi.fn(() => pending.promise);
	const viewer = show(save);
	await edit(text);
	await enter();
	await fireEvent.blur(field());
	expect(save).toHaveBeenCalledExactlyOnceWith(7, text);
	await edit('Царапина слева');
	await viewer.rerender({ photos: [photo(7, text), photo(8)] });
	pending.resolve(true);
	await tick();
	expect(field()).toHaveValue('Царапина слева');
});

it('черновик подписи переживает обновление списка и не появляется у соседнего фото с той же подписью', async () => {
	const viewer = show(async () => false);
	await edit(text);
	await viewer.rerender({ photos: [photo(7), photo(8), photo(9)] });
	expect(field()).toHaveValue(text);
	await fireEvent.click(screen.getByRole('button', { name: 'Следующее фото' }));
	expect(field()).toHaveValue('До ремонта');
	await fireEvent.click(screen.getByRole('button', { name: 'Предыдущее фото' }));
	expect(field()).toHaveValue(text);
	await viewer.rerender({ open: false });
	await viewer.rerender({ open: true });
	expect(field()).toHaveValue('До ремонта');
});
