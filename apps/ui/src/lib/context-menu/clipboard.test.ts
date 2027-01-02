import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { copyText, copyTemplate, menuClipboard } from './clipboard.svelte.js';
import { textEntry } from './templates.js';
import type { RowContext } from './types.js';

const writeText = vi.fn<(value: string) => Promise<void>>();
const row: RowContext = {
	section: 'orders',
	commands: {},
	fields: { 'заказ.номер': '817' },
	lazy: ['заказ.пароль']
};
const entry = textEntry('Текст', '{заказ.номер} · {заказ.пароль}');
beforeEach(() => {
	writeText.mockReset().mockResolvedValue();
	vi.stubGlobal('navigator', { clipboard: { writeText } });
});
afterEach(() => {
	menuClipboard.reset();
	vi.unstubAllGlobals();
});

it('копирует немедленно без чтения подробностей, при предпросмотре дожидается подтверждения', async () => {
	const loadFields = vi.fn();
	const started = copyTemplate({ ...row, loadFields }, textEntry('Номер', '{заказ.номер}'));
	expect(writeText).toHaveBeenCalledExactlyOnceWith('817');
	await started;
	await copyTemplate(
		{ ...row, loadFields },
		textEntry('Номер', '#{заказ.номер}', { preview: true })
	);
	expect(loadFields).not.toHaveBeenCalled();
	expect(writeText).toHaveBeenCalledTimes(1);
	expect(menuClipboard.preview?.text).toBe('#817');
	await menuClipboard.confirm();
	expect(writeText).toHaveBeenLastCalledWith('#817');
	expect(menuClipboard.preview).toBeNull();
});
it('при запрете записи оставляет обычный текст для ручного копирования', async () => {
	writeText.mockRejectedValueOnce(new Error('denied'));
	await copyText('Верх\nНиз');
	expect(menuClipboard.preview).toMatchObject({ text: 'Верх\nНиз', manual: true });
});
it('смена строки при открытом предпросмотре отменяет подтверждение', async () => {
	let valid = true;
	await copyTemplate(
		{ ...row, valid: () => valid },
		textEntry('Номер', '{заказ.номер}', { preview: true })
	);
	expect(menuClipboard.preview?.text).toBe('817');
	valid = false;
	await menuClipboard.confirm();
	expect(writeText).not.toHaveBeenCalled();
	expect(menuClipboard.preview).toBeNull();
});
it('не записывает частичный ответ, данные отказавшего запроса или предыдущего пользователя', async () => {
	await copyTemplate({ ...row, loadFields: async () => ({}) }, entry);
	await copyTemplate(
		{
			...row,
			loadFields: async () => {
				throw new Error('denied');
			}
		},
		entry
	);
	const started = copyTemplate(
		{ ...row, loadFields: async () => ({ 'заказ.пароль': 'пример' }) },
		entry
	);
	resetSession();
	await started;
	expect(writeText).not.toHaveBeenCalled();
	expect(menuClipboard.preview).toBeNull();
});
it('для отложенного поля запускает запись в пределах события, до завершения запроса', async () => {
	const write = vi.fn<(items: Array<Record<string, Promise<Blob>>>) => Promise<void>>(
		async (items) => {
			await items[0]!['text/plain'];
		}
	);
	vi.stubGlobal('navigator', { clipboard: { write, writeText } });
	vi.stubGlobal(
		'ClipboardItem',
		class {
			constructor(map: Record<string, Promise<Blob>>) {
				Object.assign(this, map);
			}
		}
	);
	let finish!: (v: Record<string, string>) => void;
	const started = copyTemplate(
		{ ...row, loadFields: () => new Promise((resolve) => (finish = resolve)) },
		entry
	);
	expect(write).toHaveBeenCalledOnce();
	finish({ 'заказ.пароль': 'пример' });
	await started;
	const blob = await write.mock.calls[0]![0][0]!['text/plain'];
	expect(blob?.size).toBe(new TextEncoder().encode('817 · пример').length);
	expect(writeText).not.toHaveBeenCalled();
});
