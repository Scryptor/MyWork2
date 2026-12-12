import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { OrderFile } from '$api/OrderFile';
import FolderList from './FolderList.svelte';

const entries: OrderFile[] = [
	{ name: 'Плата/BIOS 10.bin', directory: false, size: 2 },
	{ name: 'Плата/BIOS 2.bin', directory: false, size: 5 * 1024 ** 3 },
	{ name: 'Плата/Схемы', directory: true, size: 0 }
];

it('показывает короткие имена, в действия передаёт полные пути, папки расположены первыми', async () => {
	const onopen = vi.fn();
	const ondownload = vi.fn();
	const ondelete = vi.fn();
	render(
		FolderList,
		{ files: entries, onopen, ondownload, ondelete },
		{ wrapper: Tooltip.Provider }
	);
	const rows = screen.getAllByRole('listitem');
	expect(rows).toHaveLength(3);
	await userEvent.click(within(rows[0]!).getByRole('button', { name: 'Схемы' }));
	expect(onopen).toHaveBeenCalledWith('Плата/Схемы');
	expect(rows[1]).toHaveTextContent('BIOS 2.bin');
	expect(rows[1]).toHaveTextContent('5 ГБ');
	await userEvent.click(screen.getByRole('button', { name: 'Скачать: BIOS 2.bin' }));
	expect(ondownload).toHaveBeenCalledWith('Плата/BIOS 2.bin');
	await userEvent.click(screen.getByRole('button', { name: 'Удалить папку: Схемы' }));
	expect(ondelete).toHaveBeenCalledWith(entries[2]);
});

it('сортирует большие файлы по размеру и скрывает удаление в режиме чтения', async () => {
	render(
		FolderList,
		{ files: entries, onopen: vi.fn(), ondownload: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.queryByRole('button', { name: /^Удалить/ })).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Размер' }));
	expect(screen.getAllByRole('listitem')[1]).toHaveTextContent('BIOS 10.bin');
	await userEvent.click(screen.getByRole('button', { name: 'Размер' }));
	expect(screen.getAllByRole('listitem')[1]).toHaveTextContent('BIOS 2.bin');
});
