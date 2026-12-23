import { untrack } from 'svelte';
import type { DiagnosticEntry } from '$api/DiagnosticEntry';
import type { DiagnosticListQuery } from '$api/DiagnosticListQuery';
import { listDiagnostics } from '#lib/api/diagnostics.js';
import { createPagedList } from '#lib/app/paged-list.svelte.js';
import { inbox, lostAccess } from './inbox.svelte.js';

type Row = DiagnosticEntry & { id: number };

/** Номер заказа у каждого экземпляра неизменен. При переходе между карточками
 * предыдущий список вместе с запросами удаляется блоком key. */
export function createHistory(orderId: number | null) {
	let waiting = $state.raw<DiagnosticEntry[]>([]);
	const list = createPagedList<Row, DiagnosticListQuery>(async (query, signal) => {
		try {
			const page = await listDiagnostics(query, signal);
			if (!signal?.aborted && (!query.offset || !waiting.length)) waiting = page.waiting;
			return {
				items: page.items.map((row) => ({ ...row, id: row.receipt.id })),
				total: page.total
			};
		} catch (e) {
			if (!signal?.aborted) lostAccess(e);
			throw e;
		}
	});
	const reload = () => {
		if (orderId !== null) list.load({ order_id: orderId });
	};
	$effect(() => {
		if (orderId === null) return;
		untrack(reload);
		return () => list.dispose();
	});
	let seen = untrack(() => inbox.sync);
	$effect(() => {
		if (orderId === null || seen === inbox.sync) return;
		seen = inbox.sync;
		untrack(() => list.refresh());
	});
	return {
		list,
		reload,
		get waiting() {
			return waiting;
		}
	};
}
