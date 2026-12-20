// Statuses and service points of «Настройки»: the same list — rows with the count of orders, the actions on
// them, a drag order. The list is read with the archived ones; after every change the program's own copy of
// the catalogs is read again (`changed`), so the filters and the status picker follow at once.
import type { CatalogUsage } from '$api/CatalogUsage';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { ru } from '#lib/i18n/ru.js';
import { createCatalogState, type CatalogItem, type CatalogRow } from './catalog-state.svelte.js';

export interface NamedItem extends CatalogItem {
	name: string;
}

export interface NamedApi<T extends NamedItem, N, P> {
	list: () => Promise<T[]>;
	usage: () => Promise<CatalogUsage[]>;
	add: (value: N) => Promise<T>;
	update: (id: number, patch: P) => Promise<T>;
	/** `seenIds`: the order the new one was made from. */
	reorder: (orderedIds: number[], seenIds?: number[]) => Promise<void>;
}

/** The text of a refusal: the known codes of the server in words, anything else as the server says. */
export function mistake(e: unknown): string {
	if (e instanceof ApiError && e.body) {
		for (const f of e.body.fields) {
			if (f.code === 'last_issued_status') return ru.statuses.lastIssued;
			if (f.field === 'name' && f.code === 'duplicate') return ru.statuses.duplicate;
			if (f.field === 'name' && f.code === 'required') return ru.settings.required;
			if (f.field === 'name' && (f.code === 'too_long' || f.code === 'invalid')) return f.message;
		}
	}
	return errorMessage(e);
}

export function createNamedCatalog<T extends NamedItem, N, P>(
	api: NamedApi<T, N, P>,
	changed: () => Promise<unknown> | void = () => {},
	/** Whether the counts may be asked for — the server gives them only to «settings_manage». */
	withCounts: () => boolean = () => true
) {
	const state = createCatalogState<T>(
		() => api,
		(item) => item.name,
		mistake,
		withCounts,
		changed
	);
	const { load, refresh, act, reorder, row, countOf } = state;

	return {
		get loading() {
			return state.loading;
		},
		get loadError() {
			return state.loadError;
		},
		get items(): T[] {
			return state.items;
		},
		get active(): CatalogRow[] {
			return state.items.filter((i) => !i.archived).map(row);
		},
		get archived(): CatalogRow[] {
			return state.items.filter((i) => i.archived).map(row);
		},
		get rows(): CatalogRow[] {
			return [
				...state.items.filter((i) => !i.archived),
				...state.items.filter((i) => i.archived)
			].map(row);
		},
		/** `null` when the counts are not known. */
		countOf,
		load,
		refresh,
		act,
		add: (value: N) => act(() => api.add(value)),
		update: (id: number, patch: P) => act(() => api.update(id, patch)),
		reorder
	};
}

export type NamedCatalog<T extends NamedItem, N, P> = ReturnType<
	typeof createNamedCatalog<T, N, P>
>;
