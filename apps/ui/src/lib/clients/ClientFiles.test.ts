import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { Attachment } from '$api/Attachment';
import { downloadAttachment, listClientAttachments } from '#lib/api/attachments.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import ClientFiles from './ClientFiles.svelte';

vi.mock('#lib/api/attachments.js', async (original) => ({
	...(await original<typeof import('#lib/api/attachments.js')>()),
	listClientAttachments: vi.fn(),
	downloadAttachment: vi.fn(async () => {})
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
	size: 1_234_567,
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
	render(ClientFiles, { clientId: 7 }, { wrapper: Tooltip.Provider });
	const files = within(await screen.findByRole('region', { name: 'Прежние файлы клиента' }));
	const button = await files.findByRole('button', { name: 'Скачать: прошивка.bin' });
	const row = within(files.getByText('прошивка.bin').closest('li')!);
	expect(row.getByText('1,2 МБ')).toBeVisible();
	expect(row.getByText('10.12.2026')).toBeVisible();
	expect(row.queryByText('Файл не найден')).toBeNull();
	expect(listClientAttachments).toHaveBeenCalledWith(7);
	expect(files.getAllByRole('button', { name: /^Скачать/ })).toHaveLength(1);
	expect(files.getByText('Файл не найден')).toBeVisible();
	expect(files.queryByRole('button', { name: /Добавить файл|^Подпись|^Удалить/ })).toBeNull();
	await userEvent.click(button);
	expect(downloadAttachment).toHaveBeenCalledWith(firmware);
});

it('у клиента без старых файлов нет отдельного блока и кнопки загрузки', async () => {
	vi.mocked(listClientAttachments).mockResolvedValue([]);
	render(ClientFiles, { clientId: 7 }, { wrapper: Tooltip.Provider });
	await tick();
	expect(listClientAttachments).toHaveBeenCalledWith(7);
	expect(screen.queryByRole('region')).toBeNull();
	expect(screen.queryByRole('button')).toBeNull();
});
