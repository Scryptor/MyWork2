import FileText from '@lucide/svelte/icons/file-text';
import Files from '@lucide/svelte/icons/files';
import type { DocumentTarget } from '#lib/api/documents.js';
import { ru } from '#lib/i18n/ru.js';
import type { MenuItem } from '#lib/ui/DropdownMenu.svelte';

export type IntakeCopies = NonNullable<DocumentTarget['intakeCopies']>;

/** Одинаковый выбор при приёме и повторной печати из заказа. */
export function intakeCopyItems(choose: (copies: IntakeCopies) => void): MenuItem[] {
	return ([1, 2] as const).map((count) => ({
		...ru.print.intakeCopies[count],
		icon: count === 1 ? FileText : Files,
		onselect: () => choose(count)
	}));
}
