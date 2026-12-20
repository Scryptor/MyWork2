import { errorMessage } from '#lib/api/client.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';

interface Entry {
	run: () => Promise<void>;
	toastId: string;
}

let entries: Entry[] = [];

function take(entry: Entry): boolean {
	if (!entries.includes(entry)) return false;
	entries = entries.filter((e) => e !== entry);
	return true;
}

async function perform(entry: Entry): Promise<void> {
	if (!take(entry)) return;
	toast.dismiss(entry.toastId);
	try {
		await entry.run();
	} catch (e) {
		toast.show({ message: ru.app.undoFailed(errorMessage(e)), tone: 'danger' });
	}
}

/** Кнопка уведомления и Ctrl/⌘+Z вызывают одну и ту же отмену, пока уведомление на экране. */
export const undo = {
	/** Returns the end of the offer: the action can no longer be undone, its toast goes. */
	push(label: string, run: () => Promise<void>, onclose?: () => void): () => void {
		const entry: Entry = { run, toastId: '' };
		entry.toastId = toast.undoable(
			label,
			() => perform(entry),
			() => {
				// Кнопка и сочетание клавиш сначала закрывают уведомление, затем сразу вызывают perform.
				// Если отмены не было, больше не удерживаем действие и его данные.
				queueMicrotask(() => take(entry));
				onclose?.();
			}
		);
		entries = [...entries, entry];
		return () => {
			if (take(entry)) toast.dismiss(entry.toastId);
		};
	}
};

onSessionReset(() => {
	entries = [];
});
