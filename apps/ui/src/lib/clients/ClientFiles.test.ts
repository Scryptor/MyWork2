import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import type { Attachment } from '$api/Attachment';
import {
	downloadAttachment,
	listClientAttachments,
	updateAttachmentCaption
} from '#lib/api/attachments.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import ClientFiles from './ClientFiles.svelte';

vi.mock('#lib/api/attachments.js', async (original) => ({
	...(await original<typeof import('#lib/api/attachments.js')>()),
	listClientAttachments: vi.fn(),
	downloadAttachment: vi.fn(),
	updateAttachmentCaption: vi.fn()
}));

const firmware: Attachment = {
	id: 11,
	order_id: null,
	client_id: 7,
	stock_item_id: null,
	kind: 'file',
	name: 'прошивка.bin',
	caption: 'Версия 2',
	content_type: 'application/octet-stream',
	size: 256,
	width: null,
	height: null,
	legacy: false,
	missing: false,
	created_at: '2026-12-10T09:00:00'
};

afterEach(() => {
	toast.clear();
	vi.resetAllMocks();
});

it('с правом просмотра можно скачать оригинал, а редактирование и недоступный файл отключены', async () => {
	const missing = { ...firmware, id: 12, name: 'плата.brd', missing: true };
	vi.mocked(listClientAttachments).mockResolvedValue([firmware, missing]);
	render(ClientFiles, { clientId: 7, readonly: true }, { wrapper: Tooltip.Provider });
	const files = within(screen.getByRole('region', { name: 'Файлы клиента' }));
	const button = await files.findByRole('button', { name: 'Скачать: прошивка.bin' });
	expect(listClientAttachments).toHaveBeenCalledWith(7);
	expect(files.getAllByRole('button', { name: /^Скачать/ })).toHaveLength(1);
	expect(files.getByText('Файл не найден')).toBeVisible();
	expect(files.queryByRole('button', { name: /Добавить файл|^Подпись|^Удалить/ })).toBeNull();
	await userEvent.click(button);
	expect(downloadAttachment).toHaveBeenCalledWith(firmware);
});

it('после ошибки подписи можно повторить сохранение без повторного ввода', async () => {
	vi.mocked(listClientAttachments).mockResolvedValue([firmware]);
	vi.mocked(updateAttachmentCaption)
		.mockRejectedValueOnce(new Error())
		.mockResolvedValueOnce({ ...firmware, caption: 'Сборка 3' });
	render(ClientFiles, { clientId: 7, readonly: false }, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', { name: 'Подпись: прошивка.bin' }));
	const dialog = within(await screen.findByRole('dialog', { name: 'Подпись к файлу' }));
	const field = dialog.getByRole('textbox', { name: 'Подпись' });
	await userEvent.clear(field);
	await userEvent.type(field, 'Сборка 3');
	const save = dialog.getByRole('button', { name: /^Сохранить/ });
	await userEvent.click(save);
	expect(updateAttachmentCaption).toHaveBeenCalledWith(11, 'Сборка 3');
	expect(field).toHaveValue('Сборка 3');
	expect(screen.getByText('Версия 2')).toBeVisible();
	await userEvent.click(save);
	expect(await screen.findByText('Сборка 3')).toBeVisible();
});

it('отмена удаления после повторного открытия восстанавливает файл на экране', async () => {
	vi.mocked(listClientAttachments).mockResolvedValue([firmware]);
	const open = () =>
		render(ClientFiles, { clientId: 7, readonly: false }, { wrapper: Tooltip.Provider });
	const pane = open();
	await userEvent.click(await screen.findByRole('button', { name: 'Удалить файл: прошивка.bin' }));
	pane.unmount();
	open();
	expect(screen.queryByText(firmware.name)).toBeNull();
	await toast.items[0]?.action?.run();
	expect(await screen.findByText(firmware.name)).toBeVisible();
});
