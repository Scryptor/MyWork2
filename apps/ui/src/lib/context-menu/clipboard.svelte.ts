import { onSessionReset } from '#lib/app/session-reset.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { renderTemplate, templateFields } from './templates.js';
import type { RowContext, TextEntry } from './types.js';

type PendingText = (signal: AbortSignal) => Promise<string>;
interface Preview {
	title: string;
	text: string;
	manual: boolean;
	valid?: () => boolean;
}
let preview = $state.raw<Preview | null>(null);
let job: AbortController | undefined;
function reset() {
	job?.abort();
	job = undefined;
	preview = null;
}
onSessionReset(reset);

function writePending(result: Promise<string>): Promise<void> {
	// WebKit требует вызвать write в том же событии, которое выбрало команду.
	// Данные могут прийти позже. При отказе API не заменяем буфер пустой строкой.
	if (typeof ClipboardItem !== 'undefined' && navigator.clipboard?.write) {
		const blob = result.then((text) => new Blob([text], { type: 'text/plain' }));
		// Браузер может отказать раньше и не прочитать обещанный Blob.
		void blob.catch(() => {});
		return navigator.clipboard.write([new ClipboardItem({ 'text/plain': blob })]);
	}
	return result.then((text) => navigator.clipboard.writeText(text));
}

export async function copyText(
	source: string | PendingText,
	options: { title?: string; preview?: boolean; valid?: () => boolean } = {}
) {
	reset();
	const { signal } = (job = new AbortController());
	const title = options.title ?? 'Копирование';
	const immediate = typeof source === 'string';
	const result = immediate
		? Promise.resolve(source)
		: source(signal).then((text) => {
				if (signal.aborted || !text.trim()) throw new Error('Нет данных');
				return text;
			});
	try {
		if (immediate && !source.trim()) throw new Error('Нет данных');
		let manual = false;
		if (!options.preview) {
			try {
				await (immediate ? navigator.clipboard.writeText(source) : writePending(result));
			} catch {
				manual = true;
			}
		}
		const text = await result;
		if (signal.aborted) return;
		if (options.preview || manual) preview = { title, text, manual, valid: options.valid };
		else toast.show({ message: 'Скопировано', tone: 'success' });
	} catch {
		if (!signal.aborted)
			toast.show({ message: 'Не удалось получить данные для копирования.', tone: 'danger' });
	} finally {
		if (!signal.aborted) job = undefined;
	}
}

export function copyTemplate(row: RowContext, entry: TextEntry) {
	const keys = templateFields(entry.template);
	const required = keys.filter((key) => row.lazy?.includes(key));
	const format = (values: RowContext['fields']) =>
		renderTemplate(entry.template, values, entry.omitEmpty);
	const options = { title: entry.label, preview: entry.preview, valid: row.valid };
	if (!required.length) return copyText(format(row.fields), options);
	return copyText(async (signal) => {
		const extra = await row.loadFields?.(required, signal, keys);
		if (
			!extra ||
			!required.every((key) => typeof extra[key] === 'string') ||
			row.valid?.() === false
		)
			throw new Error('Данные недоступны');
		return format({ ...row.fields, ...extra });
	}, options);
}

export const menuClipboard = {
	get preview() {
		return preview;
	},
	reset,
	confirm() {
		if (!preview) return;
		if (preview.valid?.() === false) {
			reset();
			toast.show({ message: 'Запись изменилась. Откройте меню заново.', tone: 'danger' });
			return;
		}
		return copyText(preview.text, { title: preview.title, valid: preview.valid });
	}
};
