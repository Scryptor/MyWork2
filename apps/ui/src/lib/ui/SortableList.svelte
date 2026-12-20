<script lang="ts" generics="T">
	import GripVertical from '@lucide/svelte/icons/grip-vertical';
	import type { Snippet } from 'svelte';
	import { onDestroy, tick, untrack } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';

	let {
		items,
		key,
		label,
		row,
		onreorder,
		disabled = false
	}: {
		items: T[];
		key: (item: T) => number;
		label: (item: T) => string;
		row: Snippet<[T]>;
		onreorder: (ids: number[]) => void;
		disabled?: boolean;
	} = $props();

	let announcement = $state('');
	let list: HTMLElement | undefined = $state();
	/** The row being dragged, how far it is from its place, and where it would land. */
	let drag = $state<{ id: number; dy: number; to: number } | null>(null);

	/** Ends the drag in progress without a drop (the list goes away in the middle of it). */
	let abortDrag: (() => void) | null = null;
	onDestroy(() => abortDrag?.());

	/** Arrows move the row on screen at once; the parent hears of it once, after a pause or when focus leaves. */
	const PAUSE_MS = 400;
	let pending = $state<{ order: number[]; id: number; label: string } | null>(null);
	let timer: ReturnType<typeof setTimeout> | null = null;
	/** Focus goes off the handle for a moment while its row moves in the DOM: that is not «leaving». */
	let refocusing = false;
	// A list that goes away within the pause (tab, dialog, route) still sends the move: focusout is not reliable then.
	onDestroy(() => flush());

	const ids = $derived(pending?.order ?? items.map(key));
	const shown = $derived(
		pending ? pending.order.flatMap((id) => items.filter((i) => key(i) === id)) : items
	);

	// The list itself changed under the arrows (a row added or removed elsewhere): the pending order is stale.
	$effect(() => {
		const have = items.map(key);
		untrack(() => {
			if (!pending) return;
			const order = pending.order;
			if (order.length !== have.length || !order.every((id) => have.includes(id))) {
				pending = null;
				if (timer) clearTimeout(timer);
				timer = null;
			}
		});
	});

	/** Sends what the arrows made, then says where the row is: after the parent has taken it. */
	function flush() {
		if (timer) clearTimeout(timer);
		timer = null;
		const p = pending;
		pending = null;
		if (!p) return;
		const from = items.map(key);
		if (p.order.every((id, i) => id === from[i])) return;
		onreorder(p.order);
		announcement = ru.sortable.place(p.label, p.order.indexOf(p.id) + 1, p.order.length);
	}

	function moved(order: number[], id: number, to: number): number[] {
		const rest = order.filter((x) => x !== id);
		rest.splice(to, 0, id);
		return rest;
	}

	/** Where the drop line goes: next to the row that the dragged one would take the place of. */
	function marker(id: number): 'before' | 'after' | '' {
		if (!drag || drag.id === id) return '';
		const others = ids.filter((x) => x !== drag!.id);
		const at = others.indexOf(id);
		const from = ids.indexOf(drag.id);
		if (drag.to === from) return '';
		if (drag.to <= from && at === drag.to) return 'before';
		if (drag.to > from && at === drag.to - 1) return 'after';
		return '';
	}

	async function focusHandle(id: number) {
		refocusing = true;
		await tick();
		list?.querySelector<HTMLElement>(`[data-handle="${id}"]`)?.focus();
		refocusing = false;
	}

	function onkey(e: KeyboardEvent, item: T) {
		const step = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
		if (!step) return;
		e.preventDefault();
		const id = key(item);
		const from = ids.indexOf(id);
		const to = from + step;
		if (to < 0 || to >= ids.length) return;
		pending = { order: moved(ids, id, to), id, label: label(item) };
		if (timer) clearTimeout(timer);
		timer = setTimeout(flush, PAUSE_MS);
		void focusHandle(id);
	}

	function onfocusout() {
		if (!refocusing) flush();
	}

	function rows(): HTMLElement[] {
		return list ? [...list.querySelectorAll<HTMLElement>(':scope > li')] : [];
	}

	function target(centerY: number, id: number): number {
		// Index among the other rows: how many of them have their middle above the pointer.
		const others = rows().filter((_, i) => ids[i] !== id);
		let to = 0;
		for (const el of others) {
			const r = el.getBoundingClientRect();
			if (centerY > r.top + r.height / 2) to++;
		}
		return to;
	}

	function ondown(e: PointerEvent, item: T) {
		if (abortDrag || e.button !== 0) return;
		const pointer = e.pointerId;
		e.preventDefault();
		flush();
		const id = key(item);
		const handle = e.currentTarget as HTMLElement;
		try {
			handle.setPointerCapture(e.pointerId);
		} catch {
			// capture is a nicety: the window listeners below do the work
		}
		const startY = e.clientY;
		const own = rows()[ids.indexOf(id)];
		const rect = own?.getBoundingClientRect();
		const half = rect ? rect.height / 2 : 0;
		const startCenter = rect ? rect.top + half : startY;
		drag = { id, dy: 0, to: ids.indexOf(id) };
		const move = (ev: PointerEvent) => {
			if (ev.pointerId !== pointer) return;
			const dy = ev.clientY - startY;
			drag = { id, dy, to: target(startCenter + dy, id) };
		};
		const finish = (commit: boolean) => {
			abortDrag = null;
			window.removeEventListener('pointermove', move);
			window.removeEventListener('pointerup', up);
			window.removeEventListener('pointercancel', cancel);
			window.removeEventListener('keydown', escape, true);
			const d = drag;
			drag = null;
			if (!commit || !d || d.to === ids.indexOf(id)) return;
			announcement = ru.sortable.place(label(item), d.to + 1, ids.length);
			onreorder(moved(ids, id, d.to));
		};
		abortDrag = () => finish(false);
		const up = (ev: PointerEvent) => {
			if (ev.pointerId === pointer) finish(true);
		};
		const cancel = (ev: PointerEvent) => {
			if (ev.pointerId === pointer) finish(false);
		};
		// Esc takes the drag back and nothing else: it is heard in the capture phase, before the layers
		// stack and bits-ui, and stopped, so a panel or dialog under the list stays open.
		const escape = (ev: KeyboardEvent) => {
			if (ev.key !== 'Escape') return;
			ev.preventDefault();
			ev.stopPropagation();
			finish(false);
		};
		window.addEventListener('keydown', escape, true);
		window.addEventListener('pointermove', move);
		window.addEventListener('pointerup', up);
		window.addEventListener('pointercancel', cancel);
	}
</script>

<!-- focusout: the handle that moved a row is the one that has the focus. -->
<ul class="list" bind:this={list} {onfocusout}>
	{#each shown as item (key(item))}
		{@const id = key(item)}
		{@const dragging = drag?.id === id}
		<li
			class:dragging
			class:before={marker(id) === 'before'}
			class:after={marker(id) === 'after'}
			style:transform={dragging && drag ? `translateY(${drag.dy}px)` : undefined}
		>
			{#if !disabled}
				<button
					type="button"
					class="handle"
					data-handle={id}
					aria-label={ru.sortable.move(label(item))}
					onkeydown={(e) => onkey(e, item)}
					onpointerdown={(e) => ondown(e, item)}
				>
					<GripVertical size={16} aria-hidden="true" />
				</button>
			{/if}
			<div class="body">{@render row(item)}</div>
		</li>
	{/each}
</ul>
<div class="live" aria-live="polite" role="status">{announcement}</div>

<style>
	.list {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		position: relative;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-1) var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface);
	}
	li.dragging {
		z-index: 1;
		box-shadow: var(--shadow-md);
		background: var(--surface-2);
		cursor: grabbing;
	}
	li.before::before,
	li.after::after {
		content: '';
		position: absolute;
		left: 0;
		right: 0;
		height: 2px;
		background: var(--accent);
	}
	li.before::before {
		top: -3px;
	}
	li.after::after {
		bottom: -3px;
	}
	.body {
		flex: 1;
		min-width: 0;
	}
	.handle {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--control-sm);
		height: var(--control-sm);
		padding: 0;
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: var(--text-2);
		cursor: grab;
		touch-action: none;
	}
	.handle:hover {
		background: var(--surface-3);
	}
	.handle:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 1px;
	}
	@media (pointer: coarse) {
		.handle {
			width: var(--control-md);
			height: var(--control-md);
		}
	}
	.live {
		position: absolute;
		width: 1px;
		height: 1px;
		margin: -1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
</style>
