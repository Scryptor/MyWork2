// One dictionary of «Настройки → Справочники»: its values (archived ones too), how many orders use each,
// and the actions on them. Every action answers with the text of a mistake or `null`; the screen shows it.
import type { DictionaryItem } from '$api/DictionaryItem';
import type { DictionaryKind } from '$api/DictionaryKind';
import type { RewriteResult } from '$api/RewriteResult';
import {
	addDictionaryItem,
	deleteDictionaryItem,
	dictionaryUsage,
	listDictionary,
	mergeDictionary,
	renameDictionaryItem,
	reorderDictionary,
	updateDictionaryItem
} from '#lib/api/catalogs.js';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { matchesQuery } from '#lib/format/search.js';
import { ru } from '#lib/i18n/ru.js';
import { createCatalogState, type CatalogRow } from './catalog-state.svelte.js';

export interface CatalogApi {
	list: typeof listDictionary;
	usage: typeof dictionaryUsage;
	add: typeof addDictionaryItem;
	update: typeof updateDictionaryItem;
	remove: typeof deleteDictionaryItem;
	reorder: typeof reorderDictionary;
	rename: typeof renameDictionaryItem;
	merge: typeof mergeDictionary;
}

const realApi: CatalogApi = {
	list: listDictionary,
	usage: dictionaryUsage,
	add: addDictionaryItem,
	update: updateDictionaryItem,
	remove: deleteDictionaryItem,
	reorder: reorderDictionary,
	rename: renameDictionaryItem,
	merge: mergeDictionary
};

export interface Rewritten {
	error: string | null;
	changed: number;
	stockChanged: number;
	staleStock?: boolean;
}

function mistake(e: unknown): string {
	if (e instanceof ApiError && e.body) {
		for (const f of e.body.fields) {
			// `value` of a rename, `target_id` of a merge: the orders would get another warranty term.
			if (f.code === 'changes_term') return ru.dictionaries.changesTerm;
			if (f.field !== 'value') continue;
			if (f.code === 'duplicate') return ru.dictionaries.duplicate;
			if (f.code === 'required') return ru.settings.required;
			if (f.code === 'comma') return ru.dictionaries.comma;
		}
	}
	return errorMessage(e);
}

/** `withCounts`: whether the counts may be asked for — the server gives them only to «settings_manage». */
export function createCatalog(api: CatalogApi = realApi, withCounts: () => boolean = () => true) {
	let kind = $state<DictionaryKind>('device_type');
	let query = $state('');
	const state = createCatalogState<DictionaryItem>(
		() => {
			const k = kind;
			return {
				list: () => api.list(k, true),
				usage: () => api.usage(k),
				reorder: (ids, seen) => api.reorder(k, ids, seen)
			};
		},
		(item) => item.value,
		mistake,
		withCounts
	);
	const { row, refresh, act, reorder } = state;
	const matches = (i: DictionaryItem) => matchesQuery(i.value, query);

	function load(k: DictionaryKind): Promise<void> {
		if (k !== kind) {
			state.clear();
			query = '';
		}
		kind = k;
		return state.load();
	}

	async function rewrite(fn: () => Promise<RewriteResult>): Promise<Rewritten> {
		try {
			const { records_changed: changed, stock_changed: stockChanged } = await fn();
			await refresh();
			return { error: null, changed, stockChanged };
		} catch (e) {
			const staleStock =
				e instanceof ApiError &&
				e.body?.fields.some((f) => f.field === 'stock_preview' && f.code === 'stale');
			return { error: mistake(e), changed: 0, stockChanged: 0, staleStock };
		}
	}

	return {
		get kind() {
			return kind;
		},
		get loading() {
			return state.loading;
		},
		get loadError() {
			return state.loadError;
		},
		get query() {
			return query;
		},
		set query(v: string) {
			query = v;
		},
		/** Not archived values that match the search, in order. */
		get active(): CatalogRow[] {
			return state.items.filter((i) => !i.archived && matches(i)).map(row);
		},
		get archived(): CatalogRow[] {
			return state.items.filter((i) => i.archived && matches(i)).map(row);
		},
		/** All the values, whatever the search says (for the choice of a merge). */
		get all(): CatalogRow[] {
			return state.items.map(row);
		},
		load,
		refresh,
		add: (value: string) => act(() => api.add(kind, value)),
		rename: (id: number, value: string) => act(() => api.update(id, { value })),
		setArchived: (id: number, archived: boolean) => act(() => api.update(id, { archived })),
		remove: (id: number) => act(() => api.remove(id)),
		renameEverywhere: (id: number, value: string, inOrders: boolean, preview?: string) =>
			rewrite(() =>
				api.rename(id, {
					value,
					in_orders: inOrders,
					...(preview ? { stock_preview: preview } : {})
				})
			),
		merge: (targetId: number, sourceIds: number[], inOrders: boolean) =>
			rewrite(() =>
				api.merge(kind, { target_id: targetId, source_ids: sourceIds, in_orders: inOrders })
			),
		reorder
	};
}

export type Catalog = ReturnType<typeof createCatalog>;
