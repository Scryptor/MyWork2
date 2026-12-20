import { onDestroy } from 'svelte';
import type { SaveStatus } from '#lib/app/entity-editor.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';

/** У имени сотрудника и названия роли одинаковые правила закрытия окна. */
export function nameEditorClose(
	editor: SaveStatus & { flush(): Promise<boolean>; dispose(): void },
	close: () => void,
	failure: (reason: string) => string
) {
	let confirming = $state(false);
	let saving = false;
	const reason = () =>
		editor.saveState === 'conflict'
			? ru.save.conflict
			: (editor.lost ?? editor.autosave.error?.message ?? ru.api.failed);

	// При уходе со страницы диалог уже не показать.
	onDestroy(() => {
		void editor
			.flush()
			.then((ok) => {
				if (!ok) toast.show({ message: failure(reason()), tone: 'danger' });
			})
			.finally(() => editor.dispose());
	});

	return {
		get confirming() {
			return confirming;
		},
		set confirming(value: boolean) {
			confirming = value;
		},
		get reason() {
			return reason();
		},
		async request() {
			if (confirming || saving) return;
			saving = true;
			try {
				if (await editor.flush()) close();
				else confirming = true;
			} finally {
				saving = false;
			}
		},
		discard() {
			editor.drop();
			close();
		}
	};
}
