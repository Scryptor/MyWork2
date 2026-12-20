import { untrack } from 'svelte';
import { ru } from '#lib/i18n/ru.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import type { PagedList } from './paged-list.svelte.js';

/** Первую ошибку показывает сама таблица. Если строки уже есть, предлагаем повторить догрузку. */
export function toastPageFailure<Row, Q>(list: () => PagedList<Row, Q>, title: string): void {
	$effect(() => {
		const current = list();
		const error = current.error;
		if (!error || untrack(() => current.rows.length === 0)) return;
		toast.show({
			message: `${title}: ${error.message}`,
			tone: 'danger',
			action: { label: ru.common.retry, run: () => current.loadMore() }
		});
	});
}
