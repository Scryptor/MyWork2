import type { Channel } from '@tauri-apps/api/core';
import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { leaveDesktop } from './fake-desktop.js';
import { downloadExcel } from './excel.js';

const url = 'blob:http://127.0.0.1:54000/test';
const path = '/Downloads/Касса (2).xlsx';

afterEach(() => {
	toast.clear();
	leaveDesktop();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
	vi.useRealTimers();
});

async function save() {
	vi.useFakeTimers();
	vi.stubGlobal(
		'URL',
		class extends URL {
			static override createObjectURL() {
				return url;
			}
			static override revokeObjectURL() {}
		}
	);
	const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
	let channel!: Channel<string>;
	const open = vi.fn();
	mockIPC((command, args) => {
		if (command === 'watch_excel_export') {
			expect(click).not.toHaveBeenCalled();
			const payload = args as { url: string; saved: Channel<string> };
			expect(payload.url).toBe(url);
			channel = payload.saved;
		} else if (command === 'open_excel_export') open(args);
		return null;
	});
	await downloadExcel('Касса.xlsx', () =>
		Promise.resolve({ blob: new Blob(['table']), filename: null })
	);
	expect(click).toHaveBeenCalledOnce();
	return { channel, open };
}

it('показывает окончательный путь только после сохранения и открывает по идентификатору после нажатия', async () => {
	const { channel, open } = await save();
	expect(toast.items).toHaveLength(0);
	channel.onmessage(path);
	const action = toast.items[0]?.action;
	expect(action?.label).toBe(path);
	expect(open).not.toHaveBeenCalled();
	await action?.run();
	expect(open).toHaveBeenCalledExactlyOnceWith({ url });
});

it('не показывает путь следующему сотруднику', async () => {
	const { channel } = await save();
	resetSession();
	channel.onmessage(path);
	expect(toast.items).toHaveLength(0);
});

it('после выхода не начинает сохранение даже при задержке ответа сервера', async () => {
	const file = Promise.withResolvers<{ blob: Blob; filename: string | null }>();
	const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
	const pending = downloadExcel('Касса.xlsx', () => file.promise);
	resetSession();
	file.resolve({ blob: new Blob(['table']), filename: 'Выгрузка.xlsx' });
	await pending;
	expect(click).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
});
