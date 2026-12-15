import Banknote from '@lucide/svelte/icons/banknote';
import MapPin from '@lucide/svelte/icons/map-pin';
import Warehouse from '@lucide/svelte/icons/warehouse';
import type { Component } from 'svelte';
import type { AuditEntry } from '$api/AuditEntry';
import type { Checklist } from '$api/Checklist';
import { labels, readChecklist } from '#lib/checklists/inspection.js';

/** Entries that move things between the stock and an order: they carry the warehouse icon. */
const STOCK_ACTIONS = ['order.part_added', 'order.part_returned', 'order.costs_split'];

function actionIcon(action: string): Component | undefined {
	if (STOCK_ACTIONS.includes(action)) return Warehouse;
	if (['order.payment_added', 'order.payment_removed', 'order.settlement_changed'].includes(action))
		return Banknote;
	// The order went to another service point.
	if (action === 'order.moved') return MapPin;
	return undefined;
}

/** В истории показываем только суть правки. Текст пояснений и описания фото остаются в форме. */
function checklistDelta(before: Checklist | null, after: Checklist): string {
	const old = new Map(before?.results.map((r) => [r.key, r.status]));
	const current = new Map(after.results.map((r) => [r.key, r.status]));
	const changes: string[] = [];
	const defects: string[] = [];
	for (const item of before?.template.items ?? []) {
		if (!after.template.items.some((i) => i.key === item.key && i.label === item.label)) {
			changes.push(`${item.label} — пункт удалён`);
			old.delete(item.key);
		}
	}
	for (const { key, label } of after.template.items) {
		const previous = old.get(key);
		const status = current.get(key);
		if (previous === status) continue;
		const from = previous ? labels[previous] + ' → ' : '';
		const to = status ? labels[status] : 'отметка снята';
		const list = status === 'defect' ? defects : changes;
		list.push(`${label} — ${from}${to}`);
	}
	const all = [...defects, ...changes];
	const short = all.slice(0, 2);
	if (all.length > 2) short.push(`ещё ${all.length - 2}`);
	const count = after.photos.length;
	const details = [short.join(', ')];
	if (before && count !== before.photos.length)
		details.push(`Фото ${before.photos.length} → ${count}`);
	else if (!before && count) details.push(`${count} фото`);
	return details.filter(Boolean).join(' · ');
}

function historyText(e: AuditEntry): string {
	const d = e.details;
	if (!d || typeof d !== 'object' || Array.isArray(d)) return e.summary;
	if (e.action === 'order.created') {
		const sheet = readChecklist(d.checklist);
		return sheet ? [e.summary, checklistDelta(null, sheet)].filter(Boolean).join(' · ') : e.summary;
	}
	const edits = d.changes;
	if (e.action !== 'order.updated' || !edits || typeof edits !== 'object' || Array.isArray(edits))
		return e.summary;
	const parts = [e.summary];
	const both = edits.checklist && edits.outgoing_checklist;
	for (const [key, stage] of [
		['checklist', 'Приём'],
		['outgoing_checklist', 'Выдача']
	] as const) {
		const pair = edits[key];
		if (!Array.isArray(pair) || pair.length !== 2) continue;
		const before = readChecklist(pair[0]);
		const after = readChecklist(pair[1]);
		if ((!before && pair[0] !== null) || (!after && pair[1] !== null) || (!before && !after))
			continue;
		const text = after ? checklistDelta(before, after) : 'проверка удалена';
		if (text) parts.push(both ? `${stage} · ${text}` : text);
	}
	return parts.join(' · ');
}

function historyLine(e: AuditEntry, text: string) {
	const icon = actionIcon(e.action);
	return { id: e.id, at: e.at, who: e.user_name, text, ...(icon ? { icon } : {}) };
}

export function historyItems(entries: readonly AuditEntry[]) {
	return entries.map((e) => historyLine(e, historyText(e)));
}

function statusMove(e: AuditEntry): { from: number; to: number } | null {
	if (e.action !== 'order.status_changed') return null;
	const d = e.details;
	if (typeof d !== 'object' || d === null || Array.isArray(d)) return null;
	const { from, to } = d as Record<string, unknown>;
	return typeof from === 'number' && typeof to === 'number' ? { from, to } : null;
}

/**
 * «Вернуть в работу»: the status the order had before it got the current one — the newest
 * `order.status_changed` into it. Null when there is none or that status cannot be chosen now.
 * `entries` come newest first, as the server gives them.
 */
export function statusBeforeIssue(
	entries: readonly AuditEntry[],
	current: number,
	choices: readonly number[]
): number | null {
	for (const e of entries) {
		const move = statusMove(e);
		if (move?.to === current) return choices.includes(move.from) ? move.from : null;
	}
	return null;
}

/** Entries of «Статусы и сроки»: the intake, every status the order got, warranty cases. */
const TIMELINE_ACTIONS = [
	'order.created',
	'order.status_changed',
	'legacy.status',
	'order.warranty_case'
];

export function statusTimeline(entries: readonly AuditEntry[]) {
	return entries
		.filter((e) => TIMELINE_ACTIONS.includes(e.action))
		.map((e) => historyLine(e, e.summary));
}

/** A fresh first page over the entries shown: new ones on top, each entry once, newest first. */
export function mergeHistory(
	shown: readonly AuditEntry[],
	fresh: readonly AuditEntry[]
): AuditEntry[] {
	const byId = new Map(shown.map((e) => [e.id, e]));
	for (const e of fresh) byId.set(e.id, e);
	return [...byId.values()].sort((a, b) => b.id - a.id);
}

export interface HistoryCursor {
	before_at: string;
	before_id: number;
}

/**
 * The cursor after a page as the server gave it (time, then id, both falling): its last entry. The next
 * page goes on from the last page read, not from the oldest entry shown: entries added on top later (a
 * refresh) may have an earlier time when the clock went back, and would make it skip the rest.
 */
export function historyCursor(page: readonly AuditEntry[]): HistoryCursor | undefined {
	const last = page.at(-1);
	return last && { before_at: last.at, before_id: last.id };
}
