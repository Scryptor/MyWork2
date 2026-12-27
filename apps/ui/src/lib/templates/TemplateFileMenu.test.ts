import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import type { Template } from '$api/Template';
import { editorOf, templateOf } from './editor-fixtures.test-helper.js';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import TemplateFileMenu from './TemplateFileMenu.svelte';
import type { TemplateEditor } from './editor.svelte.js';

const download = vi.hoisted(() => vi.fn());
vi.mock('#lib/platform/download.js', () => ({ downloadBlob: download }));
const exportFile = vi.hoisted(() => vi.fn());
const importFile = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/document-templates.js', async (original) => ({
	...(await original<typeof import('#lib/api/document-templates.js')>()),
	exportTemplateFile: exportFile,
	importTemplateFile: importFile,
	legacyTemplate: async () => null
}));

afterEach(() => {
	toast.clear();
	download.mockReset();
	exportFile.mockReset();
	importFile.mockReset();
});

it.each([
	{ success: true, close: false },
	{ success: false, close: false },
	{ success: true, close: true }
])('поздний ответ загрузки файла не меняет другой редактор — %j', async ({ success, close }) => {
	const first = editorOf(templateOf('intake_act', []));
	const next = editorOf(templateOf('sticker', []));
	const onmisfit = vi.fn();
	const pending = Promise.withResolvers<Template>();
	importFile.mockReturnValue(pending.promise);
	const view = render(TemplateFileMenu, { editor: first, onmisfit });
	const input = view.container.querySelector('input[type="file"]')!;
	await fireEvent.change(input, { target: { files: [{ text: async () => '{}' }] } });
	await waitFor(() => expect(importFile).toHaveBeenCalledOnce());
	if (close) view.unmount();
	else await view.rerender({ editor: next });
	if (success) pending.resolve({ ...first.template, font_size_pt: 16 });
	else pending.reject(new Error('offline'));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(first.canUndo).toBe(false);
	expect(next.canUndo).toBe(false);
	expect(onmisfit).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
	first.dispose();
	next.dispose();
});

describe('TemplateFileMenu: «Сохранить в файл»', () => {
	it('when the edits cannot be saved first it says «Не сохранено» and offers to try again', async () => {
		const flush = vi.fn<() => Promise<boolean>>().mockResolvedValue(false);
		const editor = {
			kind: 'intake_act',
			current: true,
			canEdit: true,
			flush
		} as unknown as TemplateEditor;
		render(TemplateFileMenu, { editor, onmisfit: () => {} });
		await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
		await userEvent.click(await screen.findByText('Сохранить в файл…'));
		const notice = toast.items.find((t) => t.message === 'Не сохранено');
		expect(notice).toBeDefined();
		expect(notice!.action?.label).toBe('Повторить');
		expect(exportFile).not.toHaveBeenCalled();
		// «Повторить» saves the edits again and goes on with the file.
		flush.mockResolvedValue(true);
		const blob = new Blob(['{}']);
		exportFile.mockResolvedValue({ blob, filename: 'x.json' });
		await notice!.action!.run();
		expect(flush).toHaveBeenCalledTimes(2);
		expect(exportFile).toHaveBeenCalled();
		expect(download).toHaveBeenCalledWith('x.json', blob);
	});
});

it('при смене сеанса до окончания сохранения не начинает экспорт из другой базы', async () => {
	const waiting = Promise.withResolvers<boolean>();
	const editor = editorOf(templateOf('intake_act', []));
	editor.flush = () => waiting.promise;
	render(TemplateFileMenu, { editor, onmisfit: () => {} });
	await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
	await userEvent.click(await screen.findByText('Сохранить в файл…'));
	editor.dispose();
	waiting.resolve(true);
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(exportFile).not.toHaveBeenCalled();
});

it('при смене сеанса во время экспорта не предлагает файл из другой базы', async () => {
	const waiting = Promise.withResolvers<{ blob: Blob; filename: string }>();
	const editor = editorOf(templateOf('intake_act', []));
	exportFile.mockReturnValue(waiting.promise);
	render(TemplateFileMenu, { editor, onmisfit: () => {} });
	await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
	await userEvent.click(await screen.findByText('Сохранить в файл…'));
	await waitFor(() => expect(exportFile).toHaveBeenCalledOnce());
	editor.dispose();
	waiting.resolve({ blob: new Blob(['{}']), filename: 'old.json' });
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(download).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
});
