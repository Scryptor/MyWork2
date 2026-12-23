<script module lang="ts">
	/**
	 * Levels over `--z-panel` of the open panels. The panel opened last is on top, as `layers` takes it
	 * (Esc, input), wherever its portal is in the page: the order panel of the layout is in the DOM
	 * before a page's own panel, and an order opened from the client's panel went under it.
	 */
	const openLevels: number[] = [];
	/** `--z-panel` + 9 stays under `--z-scrim`. */
	const TOP_LEVEL = 9;

	function nextLevel(): number {
		return openLevels.length === 0 ? 0 : Math.min(TOP_LEVEL, Math.max(...openLevels) + 1);
	}
</script>

<script lang="ts">
	import { display } from '#lib/design/prefs.svelte.js';
	import { Portal } from 'bits-ui';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import X from '@lucide/svelte/icons/x';
	import { tick, untrack, type Snippet } from 'svelte';
	import { isEditableTarget, registerHotkey } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import IconButton from './IconButton.svelte';

	let {
		open = $bindable(false),
		title,
		titleExtra,
		actions,
		header,
		grouped = false,
		width,
		expanded = false,
		children,
		footer,
		onclose,
		onprev,
		onnext,
		returnFocusTo = null
	}: {
		open: boolean;
		title: string;
		titleExtra?: Snippet;
		/** Buttons in the top bar after the title, e.g. «⋯» on a phone (spec 6.12). */
		actions?: Snippet;
		header?: Snippet;
		/** Отступы и фон для панелей с отдельными карточками внутри. */
		grouped?: boolean;
		/** Ширина содержимого с учётом масштаба, в rem. */
		width?: number;
		expanded?: boolean;
		children: Snippet;
		footer?: Snippet;
		onclose?: () => void;
		/** May return a promise: the move waits for it (the panel saves first). */
		onprev?: () => unknown;
		onnext?: () => unknown;
		returnFocusTo?: HTMLElement | null;
	} = $props();

	const titleId = $props.id();
	let panel: HTMLElement | null = null;

	function close() {
		open = false;
		onclose?.();
	}

	/**
	 * While the panel is in the DOM: a 'panel' layer (Esc closes it) on top of the open ones, focus
	 * inside, focus back.
	 */
	function lifecycle(node: HTMLElement) {
		return untrack(() => {
			const previous = document.activeElement;
			const level = nextLevel();
			openLevels.push(level);
			node.style.setProperty('--panel-level', String(level));
			const off = layers.open('panel', close, () => node);
			panel = node;
			node.focus({ preventScroll: true });
			return () => {
				openLevels.splice(openLevels.indexOf(level), 1);
				off();
				panel = null;
				// The page stays live under the panel: focus the user moved there stays there.
				const active = document.activeElement;
				if (active && active !== document.body && !node.contains(active)) return;
				const target = returnFocusTo ?? previous;
				if (target instanceof HTMLElement && target.isConnected) {
					target.focus({ preventScroll: true });
				}
			};
		});
	}

	// Alt+↑/↓ go to the neighbouring record from anywhere, fields included, while the panel is open.
	$effect(() => {
		if (!open) return;
		const prev = onprev;
		const next = onnext;
		const offs = [
			prev ? registerHotkey('Alt+ArrowUp', () => void step(prev), { allowInFields: true }) : null,
			next ? registerHotkey('Alt+ArrowDown', () => void step(next), { allowInFields: true }) : null
		];
		return () => {
			for (const off of offs) off?.();
		};
	});

	/** Native controls that move their own value with the arrows. */
	function ownsArrows(target: EventTarget | null): boolean {
		return (
			target instanceof HTMLInputElement && (target.type === 'radio' || target.type === 'range')
		);
	}

	// ↑/↓ with focus in the panel; fields and widgets that handled the arrow (bits-ui) keep it.
	function onkeydown(e: KeyboardEvent) {
		if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
		const go = e.key === 'ArrowUp' ? onprev : e.key === 'ArrowDown' ? onnext : undefined;
		if (!go || isEditableTarget(e.target) || ownsArrows(e.target)) return;
		e.preventDefault();
		void step(go);
	}

	/**
	 * Every move to the neighbouring record (‹ ›, ↑↓, Alt+↑↓). On the first or last record the focused
	 * ‹ or › turns disabled and the browser drops focus to the page: keep it in the panel.
	 */
	async function step(go: (() => unknown) | undefined) {
		await go?.();
		await tick();
		const active = document.activeElement;
		const lost =
			!active ||
			active === document.body ||
			(active instanceof HTMLButtonElement && active.disabled);
		if (lost) panel?.focus({ preventScroll: true });
	}
</script>

<Portal>
	{#if open}
		<div
			{@attach lifecycle}
			class="slide-over"
			class:grouped
			style:width={width !== undefined && !display.phone && !expanded ? width + 'rem' : undefined}
			class:adaptive={width !== undefined}
			class:phone={display.phone}
			class:expanded
			role="dialog"
			aria-labelledby={titleId}
			tabindex="-1"
			{onkeydown}
		>
			<div class="head" class:condensed={!!titleExtra && !display.phone}>
				<div class="bar">
					{#if display.phone}
						<IconButton label={ru.common.back} icon={ArrowLeft} onclick={close} />
					{/if}
					<h2 id={titleId} title={titleExtra ? title : undefined}>{title}</h2>
					{#if titleExtra}<div class="title-extra">{@render titleExtra()}</div>{/if}
					<div class="tools">
						{#if onprev || onnext}
							<IconButton
								label={ru.panel.prev}
								icon={ChevronLeft}
								disabled={!onprev}
								onclick={() => step(onprev)}
							/>
							<IconButton
								label={ru.panel.next}
								icon={ChevronRight}
								disabled={!onnext}
								onclick={() => step(onnext)}
							/>
						{/if}
						{@render actions?.()}
						{#if !display.phone}
							<IconButton label={ru.common.close} icon={X} onclick={close} />
						{/if}
					</div>
				</div>
				{@render header?.()}
			</div>
			<div class="body">{@render children()}</div>
			{#if footer}<div class="foot">{@render footer()}</div>{/if}
		</div>
	{/if}
</Portal>

<style>
	.slide-over {
		position: fixed;
		z-index: calc(var(--z-panel) + var(--panel-level, 0));
		top: 0;
		right: 0;
		bottom: 0;
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		width: min(var(--panel-width), 100vw - 3rem);
		border-left: 1px solid var(--border);
		border-radius: var(--radius-lg) 0 0 var(--radius-lg);
		background: var(--surface);
		color: var(--text);
		box-shadow: var(--shadow-lg);
		outline: none;
		animation: slide-in var(--duration-slow) var(--ease-out);
	}
	.slide-over.expanded,
	.slide-over.phone {
		left: 0;
		width: auto;
		border: 0;
		border-radius: 0;
	}
	.adaptive .head {
		max-height: 48%;
		overflow: auto;
	}
	.head {
		flex: none;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-3) var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.phone .head {
		padding-left: var(--space-3);
	}
	.head.condensed {
		gap: var(--space-1-5);
		padding-inline: var(--space-3);
	}
	.condensed h2 {
		flex: 0 1 auto;
	}
	@media (pointer: coarse) {
		.condensed .bar {
			gap: 0;
		}
	}
	.condensed .title-extra {
		flex: 1 0 auto;
		min-width: 0;
		display: flex;
		align-items: center;
	}
	.phone .title-extra {
		order: 1;
		flex-basis: 100%;
		min-width: 0;
	}
	.bar {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.tools {
		display: contents;
	}
	/* На телефоне при крупном масштабе переносим действия вместе, сохраняя место для номера. */
	.phone .bar {
		flex-wrap: wrap;
	}
	.phone h2 {
		flex-basis: calc(2 * var(--control-md));
	}
	.phone .tools {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--space-1);
		margin-inline-start: auto;
	}
	h2 {
		flex: 1;
		min-width: 0;
		margin: 0;
		overflow: hidden;
		font-size: var(--text-lg);
		font-weight: 600;
		line-height: var(--leading-tight);
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.body {
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		padding: var(--space-3) var(--space-4);
	}
	.foot {
		flex: none;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border-top: 1px solid var(--border);
	}
	.grouped .body {
		background: var(--bg);
		padding: var(--space-2);
	}
	.grouped .head,
	.grouped .foot {
		padding-block: var(--space-2);
	}
	.grouped.phone .foot {
		padding-inline: var(--space-2);
		gap: var(--space-1-5);
	}
	@keyframes slide-in {
		from {
			transform: translateX(100%);
		}
	}
</style>
