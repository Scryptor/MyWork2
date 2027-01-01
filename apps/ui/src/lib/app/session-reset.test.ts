import type { AppSettings } from '$api/AppSettings';
import { describe, expect, it, vi } from 'vitest';
import { app } from '#lib/app/context.svelte.js';
import { clearAttachmentCache } from '#lib/api/attachments.js';
import { createEntityEditor } from '#lib/app/entity-editor.svelte.js';
import { summary } from '#lib/app/summary.svelte.js';
import { undo } from '#lib/app/undo.svelte.js';
import { forgetDraft, INTAKE_DRAFT_KEY } from '#lib/intake/draft.js';
import { orderPanel } from '#lib/orders/panel.svelte.js';
import { savedViews } from '#lib/orders/saved-views.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import {
	confirmSessionEnd,
	discardQueues,
	sessionEpoch,
	hasUnsaved,
	onSessionReset,
	resetSession,
	settleQueues,
	trackQueue
} from './session-reset.js';
import { POINTS, STATUSES, user } from './fixtures.test-helper.js';

describe('queues', () => {
	it('settleQueues sends what waits and says nothing is left', async () => {
		let left = true;
		const flush = vi.fn(async () => ((left = false), true));
		const off = trackQueue({ unsaved: () => left, flush, discard: () => (left = false) });
		expect(hasUnsaved()).toBe(true);
		expect(await settleQueues(1000)).toBe(true);
		expect(flush).toHaveBeenCalledTimes(1);
		off();
	});

	it('a queue that cannot send leaves unsaved changes', async () => {
		const discard = vi.fn();
		const off = trackQueue({ unsaved: () => true, flush: async () => false, discard });
		expect(await settleQueues(1000)).toBe(false);
		discardQueues();
		expect(discard).toHaveBeenCalled();
		off();
	});

	it('a queue whose send failed asks, though nothing waits in it any more (a refused deletion)', async () => {
		const off = trackQueue({ unsaved: () => false, flush: async () => false, discard: () => {} });
		expect(hasUnsaved()).toBe(false);
		expect(await settleQueues(1000)).toBe(false);
		off();
	});

	it('a queue that hangs is given up after the timeout', async () => {
		vi.useFakeTimers();
		const off = trackQueue({
			unsaved: () => true,
			flush: () => new Promise<boolean>(() => {}),
			discard: () => {}
		});
		const settled = settleQueues(5000);
		await vi.advanceTimersByTimeAsync(5000);
		expect(await settled).toBe(false);
		off();
		vi.useRealTimers();
	});

	it('an editor registers its queue until it is disposed', async () => {
		const save = vi.fn(async (patch: { name?: string }, version: number) => ({
			id: 1,
			version: version + 1,
			name: patch.name ?? ''
		}));
		const ed = createEntityEditor({
			initial: { id: 1, version: 1, name: 'a' },
			fields: ['name'],
			load: async () => ({ id: 1, version: 1, name: 'a' }),
			save
		});
		ed.autosave.edit('name', 'b');
		expect(hasUnsaved()).toBe(true);
		// Signing out does not wait for the 600 ms of the pause: the edit goes at once.
		expect(await settleQueues(1000)).toBe(true);
		expect(save).toHaveBeenCalledWith({ name: 'b' }, 1);
		expect(hasUnsaved()).toBe(false);

		vi.useFakeTimers();
		try {
			ed.autosave.edit('name', 'c');
			await vi.advanceTimersByTimeAsync(600);
			expect(save).toHaveBeenCalledTimes(2);
			expect(save).toHaveBeenLastCalledWith({ name: 'c' }, 2);
			ed.autosave.edit('name', 'd');
			resetSession();
			expect(hasUnsaved()).toBe(false);
			await vi.advanceTimersByTimeAsync(600);
			expect(save).toHaveBeenCalledTimes(2);
		} finally {
			ed.dispose();
			vi.useRealTimers();
		}
	});
});

describe('resetSession', () => {
	it('every singleton of the session goes back to its start', () => {
		app.set({
			server: {
				vps_id: null,
				app: 'mw',
				version: '0.1.0',
				api_version: 1,
				cash_ledger: true,
				cash_opening: true,
				legacy_cash_review: false,
				status_visibility: true,
				serial_kind: true,
				firm_link_icons: true,
				stock_operations: true,
				stock_catalog: true,
				warranty_refund: true,
				stock_entry_purchase: true,
				thermal_labels: false,
				auth_required: true,
				has_users: true,
				setup_required: false,
				server_time: '2026-11-15T10:24:00'
			},
			me: user(),
			statuses: STATUSES,
			points: POINTS,
			settings: {} as AppSettings
		});
		orderPanel.id = 5;
		const sent: string[] = [];
		const stop = onSessionReset(() => void sent.push('x'));
		undo.push('№ 1', async () => {});
		toast.show({ message: 'старое' });
		clearAttachmentCache();
		expect(toast.items.length).toBeGreaterThan(0);

		resetSession();

		expect(orderPanel.id).toBeNull();
		expect(toast.items).toEqual([]);
		expect(summary.current).toBeNull();
		expect(() => app.me).toThrow();
		expect(app.stockCatalogSupported).toBe(false);
		expect(savedViews.list).toEqual([]);
		expect(sent).toEqual(['x']);
		stop();
	});
});

describe('the intake draft', () => {
	it('an expired session (the reset of the login page) keeps it; signing out removes it', () => {
		localStorage.setItem(INTAKE_DRAFT_KEY, '{"owner":5}');
		resetSession();
		expect(localStorage.getItem(INTAKE_DRAFT_KEY)).toBe('{"owner":5}');
		forgetDraft();
		expect(localStorage.getItem(INTAKE_DRAFT_KEY)).toBeNull();
	});
});

describe('queued actions', () => {
	it('an action still waiting when the session ends sends no request', async () => {
		let release: () => void = () => {};
		const slow = new Promise<void>((resolve) => (release = resolve));
		type R = { id: number; version: number; name: string };
		const ed = createEntityEditor<R, 'name'>({
			initial: { id: 1, version: 1, name: 'a' },
			fields: ['name'],
			load: async () => ({ id: 1, version: 1, name: 'a' }),
			save: async (p, v) => {
				await slow;
				return { id: 1, version: v + 1, name: p.name ?? '' };
			}
		});
		ed.autosave.commit('name', 'b');
		const action = vi.fn(async (v: number) => ({ id: 1, version: v + 1, name: 'x' }));
		const before = sessionEpoch();
		let settled = false;
		void ed.run(action).then(() => (settled = true));
		// The action waits behind the save; the user signs out meanwhile.
		resetSession();
		expect(sessionEpoch()).toBe(before + 1);
		release();
		await new Promise((r) => setTimeout(r, 20));
		expect(action).not.toHaveBeenCalled();
		expect(settled).toBe(false);
		ed.dispose();
	});

	it('an action of the same session still runs', async () => {
		type R = { id: number; version: number; name: string };
		const ed = createEntityEditor<R, 'name'>({
			initial: { id: 1, version: 1, name: 'a' },
			fields: ['name'],
			load: async () => ({ id: 1, version: 1, name: 'a' }),
			save: async (p, v) => ({ id: 1, version: v + 1, name: p.name ?? '' })
		});
		const action = vi.fn(async (v: number) => ({ id: 1, version: v + 1, name: 'x' }));
		await ed.run(action);
		expect(action).toHaveBeenCalledOnce();
		ed.dispose();
	});
});

describe('явный выбор перед завершением сеанса', () => {
	it('обычный flush не спрашивает, повторный выход не открывает второе окно', async () => {
		const reply = Promise.withResolvers<boolean>();
		const beforeSessionEnd = vi.fn(() => reply.promise);
		const off = trackQueue({
			beforeSessionEnd,
			unsaved: () => true,
			flush: async () => false,
			discard: vi.fn()
		});
		try {
			expect(await settleQueues()).toBe(false);
			expect(beforeSessionEnd).not.toHaveBeenCalled();
			const first = confirmSessionEnd();
			expect(await confirmSessionEnd()).toBe(false);
			expect(beforeSessionEnd).toHaveBeenCalledTimes(1);
			reply.resolve(false);
			expect(await first).toBe(false);
		} finally {
			off();
		}
		expect(await confirmSessionEnd()).toBe(true);
	});
	it('после смены сеанса старое подтверждение не даёт выйти из нового', async () => {
		const pending = Promise.withResolvers<boolean>();
		const off = trackQueue({
			beforeSessionEnd: () => pending.promise,
			unsaved: () => true,
			flush: async () => false,
			discard: vi.fn()
		});
		const first = confirmSessionEnd();
		resetSession();
		off();
		expect(await confirmSessionEnd()).toBe(true);
		pending.resolve(true);
		expect(await first).toBe(false);
	});
});
