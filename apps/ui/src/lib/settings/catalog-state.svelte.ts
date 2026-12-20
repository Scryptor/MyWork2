import type { CatalogUsage } from '$api/CatalogUsage';
import { errorMessage } from '#lib/api/client.js';
import { movedId, putOrder } from './order.js';

export interface CatalogItem {
	id: number;
	sort_order: number;
	archived: boolean;
}

export interface CatalogRow {
	id: number;
	label: string;
	archived: boolean;
	/** Число использований неизвестно, если нет права или чтение не удалось. */
	count: number | null;
}

interface Source<T> {
	list: () => Promise<T[]>;
	usage: () => Promise<CatalogUsage[]>;
	reorder: (orderedIds: number[], seenIds: number[]) => Promise<void>;
}

function usageCounts(usage: CatalogUsage[] | null): Record<number, number> | null {
	return usage === null ? null : Object.fromEntries(usage.map((u) => [u.id, u.count]));
}

/** Видимые строки меняются местами между собой. Скрытые остаются на своих местах. */
export function mergeOrder(full: number[], visibleOrdered: number[]): number[] {
	let next = 0;
	return full.map((id) => (visibleOrdered.includes(id) ? visibleOrdered[next++]! : id));
}

export function createCatalogState<T extends CatalogItem>(
	source: () => Source<T>,
	label: (item: T) => string,
	mistake: (error: unknown) => string,
	withCounts: () => boolean,
	changed?: () => Promise<unknown> | void
) {
	let items = $state.raw<T[]>([]);
	let counts = $state.raw<Record<number, number> | null>({});
	let loading = $state(true);
	let loadError = $state<string | null>(null);
	let section = 0;
	let seq = 0;
	let pendingReads = 0;

	const sorted = (list: T[]) =>
		[...list].sort((a, b) => a.sort_order - b.sort_order || a.id - b.id);
	const countOf = (id: number) => (counts === null ? null : (counts[id] ?? 0));
	const row = (i: T): CatalogRow => ({
		id: i.id,
		label: label(i),
		archived: i.archived,
		count: countOf(i.id)
	});

	function clear() {
		section++;
		seq++;
		items = [];
		counts = {};
	}

	function load(): Promise<void> {
		loading = true;
		loadError = null;
		return refresh();
	}

	function refresh() {
		return read(source());
	}

	async function read(api: Source<T>): Promise<void> {
		const mine = ++seq;
		pendingReads++;
		try {
			const [list, usage] = await Promise.all([
				api.list(),
				withCounts() ? api.usage().catch(() => null) : null
			]);
			if (mine !== seq) return;
			items = sorted(list);
			counts = usageCounts(usage);
			loadError = null;
		} catch (e) {
			if (mine === seq) loadError = errorMessage(e);
		} finally {
			pendingReads--;
			if (mine === seq) loading = false;
		}
	}

	async function tell() {
		try {
			await changed?.();
		} catch {
			// Общий список перечитается при следующем запуске. Здесь уже показаны свежие данные.
		}
	}

	async function act(fn: () => Promise<unknown>): Promise<string | null> {
		const current = section;
		const api = source();
		try {
			await fn();
		} catch (e) {
			if (current === section) void read(api);
			return mistake(e);
		}
		if (current === section) await Promise.all([read(api), tell()]);
		return null;
	}

	async function reorder(visibleIds: number[]): Promise<string | null> {
		// Включая повтор после конфликта, пишем только в исходный справочник.
		const current = section;
		const api = source();
		const before = items;
		const activeIds = before.filter((i) => !i.archived).map((i) => i.id);
		const fullActive = mergeOrder(activeIds, visibleIds);
		const order = [...fullActive, ...before.filter((i) => i.archived).map((i) => i.id)];
		const shown = sorted(before.map((i) => ({ ...i, sort_order: order.indexOf(i.id) })));
		items = shown;
		try {
			const saved = await putOrder({
				ordered: order,
				seen: before.map((i) => i.id),
				moved: movedId(activeIds, fullActive),
				put: api.reorder,
				fresh: async () => sorted(await api.list()).map((i) => i.id)
			});
			if (current === section && (saved !== order || items !== shown || pendingReads > 0))
				await read(api);
		} catch (e) {
			if (items === shown) items = before;
			else if (current === section) await read(api);
			return errorMessage(e);
		}
		await tell();
		return null;
	}

	return {
		get loading() {
			return loading;
		},
		get loadError() {
			return loadError;
		},
		get items() {
			return items;
		},
		get counts() {
			return counts;
		},
		countOf,
		row,
		clear,
		load,
		refresh,
		act,
		reorder
	};
}
