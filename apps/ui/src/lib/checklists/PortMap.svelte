<script lang="ts">
	import { tick } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import Check from '@lucide/svelte/icons/check';
	import X from '@lucide/svelte/icons/x';
	import { display } from '#lib/design/prefs.svelte.js';
	import { layout } from './contour.js';
	import { isPort, outlines, sides, movePort, portPositions } from './positions.js';
	import { portShapes } from './ports.js';
	import { labels } from './inspection.js';
	import CheckIcon from './CheckIcon.svelte';
	import DeviceOutline from './DeviceOutline.svelte';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import type { ChecklistOutline } from '$api/ChecklistOutline';
	import type { ChecklistResult } from '$api/ChecklistResult';
	let {
		items,
		outline,
		selected,
		results = [],
		onselect,
		onmove,
		onpreview
	}: {
		items: ChecklistItem[];
		outline: ChecklistOutline;
		selected?: string;
		results?: ChecklistResult[];
		onselect: (key: string) => void;
		onmove?: (updated: ChecklistItem[]) => void;
		onpreview?: (items: ChecklistItem[] | undefined) => void;
	} = $props();
	const marks = { ok: '✓', defect: '!', skipped: '–', absent: '×' };
	const marked = $derived(new Map(results.map((r) => [r.key, r.status])));
	const ports = $derived(items.filter(isPort));
	const positions = $derived(portPositions(ports));
	const scale = $derived(display.value.scale);
	const pad = $derived(Math.ceil((onmove ? 24 : 36) * scale));
	let width = $state(0);
	const { rim, size, pins } = $derived(
		layout(outline, ports, (width || 520) - pad * 2, scale, !onmove)
	);
	const surfaces = $derived([
		...sides.filter((s) => !rim.edges.includes(s.key)),
		...(!onmove ? [{ key: undefined, title: 'Без расположения' }] : [])
	]);
	let viewport: HTMLDivElement;
	let body: HTMLDivElement;
	const buttons = new SvelteMap<string, HTMLButtonElement>();
	function measure(el: HTMLElement) {
		const update = () => {
			if (el === viewport) width = el.clientWidth;
			else {
				menuWidth = el.offsetWidth;
				menuHeight = el.offsetHeight;
			}
		};
		update();
		if (typeof ResizeObserver === 'undefined') return;
		// После первой отрисовки изменение размера схемы может менять высоту наблюдаемой области.
		// Объединяем уведомления и измеряем после завершения текущего цикла ResizeObserver.
		let frame: number | undefined;
		const observer = new ResizeObserver(() => {
			if (frame !== undefined) return;
			frame = requestAnimationFrame(() => {
				frame = undefined;
				update();
			});
		});
		observer.observe(el);
		return () => {
			observer.disconnect();
			if (frame !== undefined) cancelAnimationFrame(frame);
		};
	}
	let pending = $state<{ key: string; fraction?: number }>();
	let drag = $state<{
		id: number;
		x: number;
		y: number;
		dx: number;
		dy: number;
		started: boolean;
		before: typeof pending;
	}>();
	const active = $derived(pins.find((p) => p.key === pending?.key));
	const zones = $derived(
		active
			? rim.zones(
					active.icon,
					size,
					pins.filter((p) => p !== active)
				)
			: []
	);
	// Масштаб и размер окна меняют периметр даже у выбранного неподвижного маркера.
	const distance = $derived(
		pending?.fraction === undefined ? (active?.d ?? 0) : pending.fraction * rim.length
	);
	const changed = $derived(active !== undefined && Math.abs(distance - active.d) > 0.01);
	const preview = $derived(
		changed ? movePort(items, pending!.key, rim.position(distance)) : undefined
	);
	const shown = $derived(new Map((preview ?? items).map((i) => [i.key, i.label])));
	const here = $derived(rim.point(distance));
	const vertical = $derived(Math.abs(Math.sin(here.angle)) > Math.SQRT1_2);
	const held = new SvelteMap<string, number>();
	const stationary = $derived(!drag?.started);

	function title(item: ChecklistItem, marker: boolean) {
		const action = onmove ? (marker ? 'Переместить ' : 'Выбрать ') : 'Показать ';
		const status = marked.get(item.key);
		return action + shown.get(item.key) + (status ? ' · ' + labels[status] : '');
	}

	function focus(key: string) {
		buttons.get(key)?.focus({ preventScroll: true });
	}

	export function cancel() {
		const old = drag;
		if (old && active && buttons.get(active.key)?.hasPointerCapture(old.id))
			buttons.get(active.key)?.releasePointerCapture(old.id);
		pending = undefined;
		drag = undefined;
		held.clear();
		onpreview?.(undefined);
	}

	export function choose(key: string) {
		cancel();
		start(key);
		const button = buttons.get(key);
		button?.focus({ preventScroll: true });
		button?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
	}

	function finish(accept: boolean) {
		if (!active) return;
		const key = active.key;
		if (accept && preview) onmove?.(preview);
		cancel();
		void tick().then(() => focus(key));
	}

	function start(key: string) {
		if (changed || drag) return;
		onselect(key);
		const pin = pins.find((p) => p.key === key);
		if (onmove && pin) pending = { key };
	}

	function shift(d: number) {
		if (!pending) return;
		pending = { key: pending.key, fraction: d / rim.length };
		onpreview?.(preview);
	}

	function step(arrow: string, fast: boolean, repeat = false) {
		if (!pending || drag) return;
		const horizontal = arrow === 'ArrowLeft' || arrow === 'ArrowRight';
		const { angle } = here;
		const sin = Math.sin(angle),
			cos = Math.cos(angle);
		const component = horizontal ? cos : sin;
		const sign = arrow === 'ArrowRight' || arrow === 'ArrowDown' ? 1 : -1;
		const tangent = Math.abs(component) > 0.001 ? component : horizontal ? sin : cos;
		if (!repeat || !held.has(arrow)) held.set(arrow, sign * Math.sign(tangent));
		shift(rim.step(distance, held.get(arrow)! * (fast ? 16 : 2), zones));
		focus(pending.key);
	}

	function keydown(event: KeyboardEvent, key?: string) {
		if (!onmove || event.isComposing || event.defaultPrevented) return;
		const arrow =
			event.key.startsWith('Arrow') && !event.ctrlKey && !event.metaKey && !event.altKey;
		const enter = event.key === 'Enter' || event.key === ' ';
		if (event.key === 'Escape' && pending) {
			event.preventDefault();
			event.stopPropagation();
			finish(false);
		} else if (arrow || enter) {
			if (!key || drag) return;
			event.preventDefault();
			event.stopPropagation();
			if (enter && event.repeat) return;
			if (enter && pending?.key === key) finish(true);
			else {
				if (key !== pending?.key) start(key);
				if (arrow && key === pending?.key) step(event.key, event.shiftKey, event.repeat);
			}
		}
	}

	// Первый Esc принадлежит точке, даже когда фокус уже перешёл к кнопке подтверждения.
	$effect(() => {
		if (!pending) return;
		const escape = (e: KeyboardEvent) => {
			if (e.key === 'Escape') keydown(e);
		};
		window.addEventListener('keydown', escape, true);
		return () => window.removeEventListener('keydown', escape, true);
	});

	function hit(event: MouseEvent) {
		const rect = body.getBoundingClientRect();
		const x = event.clientX - rect.left,
			y = event.clientY - rect.top;
		const current = pins.map((p) => (p.key === pending?.key ? { ...p, d: distance } : p));
		return { x, y, pin: rim.closest(x, y, size, current) };
	}

	function down(event: PointerEvent) {
		if (!onmove || drag || !event.isPrimary || event.button !== 0) return;
		const { x, y, pin } = hit(event);
		if (changed && pin.key !== pending?.key) return;
		const before = pending;
		if (pin.key !== pending?.key) start(pin.key);
		event.preventDefault();
		focus(pin.key);
		const p = rim.point(pin.d);
		buttons.get(pin.key)?.setPointerCapture(event.pointerId);
		drag = {
			id: event.pointerId,
			x: event.clientX,
			y: event.clientY,
			dx: x - p.x,
			dy: y - p.y,
			started: false,
			before
		};
	}

	function move(event: PointerEvent) {
		if (!pending || !drag || drag.id !== event.pointerId) return;
		if (!drag.started && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 3) return;
		drag.started = true;
		const rect = body.getBoundingClientRect();
		const d = rim.nearest(
			event.clientX - rect.left - drag.dx,
			event.clientY - rect.top - drag.dy,
			distance
		);
		shift(rim.snap(d, zones));
	}

	function end(event: PointerEvent, abort: boolean) {
		if (!drag || drag.id !== event.pointerId) return;
		if (abort) {
			pending = drag.before;
			onpreview?.(preview);
			if (pending) {
				onselect(pending.key);
				focus(pending.key);
			}
		} else move(event);
		drag = undefined;
	}

	// При тесной раскладке прокручиваем только рисунок, не уводим сотрудника от строки проверки.
	$effect(() => {
		const key = active?.key ?? selected;
		const pin = pins.find((i) => i.key === key);
		if (!pin || !stationary) return;
		const point = pending ? here : rim.point(pin.d);
		const x = point.x + pad,
			y = point.y + pad;
		const margin = changed ? 105 * scale : pad;
		const scroll = (center: number, start: number, area: number) => {
			const reserve = Math.min(area / 2, margin);
			return Math.max(center - area + reserve, Math.min(start, center - reserve));
		};
		viewport.scrollLeft = scroll(x, viewport.scrollLeft, viewport.clientWidth);
		viewport.scrollTop = scroll(y, viewport.scrollTop, viewport.clientHeight);
	});

	let menuWidth = $state(0);
	let menuHeight = $state(0);
	const menu = $derived.by(() => {
		const dx = -Math.sin(here.angle),
			dy = Math.cos(here.angle);
		const place = (p: number, normal: number, s: number, max: number) => {
			const inner = Math.min(max / 2, s / 2 + size * 0.55 + 4);
			return Math.max(inner, Math.min(max - inner, p + normal * inner));
		};
		return {
			x: place(here.x, dx, menuWidth, rim.width),
			y: place(here.y, dy, menuHeight, rim.height)
		};
	});
</script>

<svelte:window onkeyup={(e) => held.delete(e.key)} onblur={() => held.clear()} />

{#snippet socket(icon: string, diameter: number)}
	<svg
		width={diameter}
		height={diameter}
		viewBox={icon === 'rj45' ? '0 -0.5 24 24' : '0 0 24 24'}
		aria-hidden="true"
		fill="var(--surface-2)"
		stroke-linejoin="round"
		stroke-linecap="round"
		stroke-width="1.8"
		stroke="currentColor"
	>
		<path d={portShapes.get(icon)} />
	</svg>
{/snippet}

<div class="map" role="group" aria-label="Схема разъёмов · {outlines[outline]}">
	<div class="viewport" class:compact={!onmove} bind:this={viewport} {@attach measure}>
		<div class="stage" style:width={rim.width + 'px'} style:padding={pad + 'px'}>
			<div
				class="body"
				bind:this={body}
				style:height={rim.height + 'px'}
				class:deciding={changed && stationary}
			>
				<DeviceOutline {outline} />
				{#if active && changed}
					{@const prior = rim.glyph(active.icon, active.d, size)}
					<div
						class="ghost"
						style:left={prior.x + 'px'}
						style:top={prior.y + 'px'}
						style:rotate={prior.angle + 'rad'}
					>
						{@render socket(active.icon, prior.diameter)}
					</div>
				{/if}
				{#each pins as pin (pin.key)}
					{@const g = rim.glyph(pin.icon, pin.key === pending?.key ? distance : pin.d, size)}
					{@const status = marked.get(pin.key)}
					<button
						type="button"
						class="pin"
						{@attach (node) => {
							buttons.set(pin.key, node);
							return () => {
								buttons.delete(pin.key);
							};
						}}
						class:editable={!!onmove}
						class:dragging={!!drag?.started && pin === active}
						data-status={status}
						aria-label={title(pin, true)}
						aria-pressed={pin.key === selected}
						title={shown.get(pin.key)}
						aria-disabled={changed && pin !== active}
						style:left={g.x + 'px'}
						style:top={g.y + 'px'}
						style:width={(g.a + g.r) * 2 + 'px'}
						style:height={(g.b + g.r) * 2 + 'px'}
						style:rotate={g.angle + 'rad'}
						onpointerdown={down}
						onpointermove={move}
						onpointerup={(e) => end(e, false)}
						onpointercancel={(e) => end(e, true)}
						onlostpointercapture={(e) => end(e, true)}
						onkeydown={(e) => keydown(e, pin.key)}
						onclick={(e) => {
							if (!e.detail) start(pin.key);
							else if (!onmove) onselect(hit(e).pin.key);
						}}
					>
						{@render socket(pin.icon, g.diameter)}
						{#if status}<b aria-hidden="true" style:rotate={-g.angle + 'rad'}>{marks[status]}</b
							>{/if}
					</button>
				{/each}
				{#if changed && stationary}
					<div
						class="decision"
						class:vertical={vertical && rim.height > 138 * scale}
						{@attach measure}
						style:left={menu.x + 'px'}
						style:top={menu.y + 'px'}
					>
						<button
							type="button"
							aria-label="Подтвердить перемещение"
							aria-keyshortcuts="Enter"
							onclick={() => finish(true)}
						>
							<Check size={18} aria-hidden="true" />
						</button>
						<button
							type="button"
							aria-label="Отменить перемещение"
							aria-keyshortcuts="Escape"
							onclick={() => finish(false)}
						>
							<X size={18} aria-hidden="true" />
						</button>
					</div>
				{/if}
			</div>
		</div>
	</div>
	{#if active}
		<div class="help">
			<span
				>{display.phone
					? 'Тяните по контуру или двигайте стрелками.'
					: 'Тяните по контуру или нажимайте стрелки. Shift — крупный шаг. Enter — принять, Esc — отменить.'}</span
			>
			<div class="arrows">
				<button
					type="button"
					aria-label={vertical ? 'Сдвинуть вверх' : 'Сдвинуть влево'}
					onclick={(e) => step(vertical ? 'ArrowUp' : 'ArrowLeft', e.shiftKey)}
					>{vertical ? '↑' : '←'}</button
				>
				<button
					type="button"
					aria-label={vertical ? 'Сдвинуть вниз' : 'Сдвинуть вправо'}
					onclick={(e) => step(vertical ? 'ArrowDown' : 'ArrowRight', e.shiftKey)}
					>{vertical ? '↓' : '→'}</button
				>
			</div>
		</div>
	{/if}
	{#each surfaces as surface (surface.title)}
		{@const sockets = ports
			.filter((i) => positions.get(i.key)?.side === surface.key)
			.sort((a, b) => (positions.get(a.key)?.offset ?? 0) - (positions.get(b.key)?.offset ?? 0))}
		{#if sockets.length}
			<div class="surface">
				<span>{surface.title}</span>
				{#each sockets as item (item.key)}
					{@const status = marked.get(item.key)}
					<button
						type="button"
						aria-label={title(item, false)}
						aria-pressed={selected === item.key}
						data-status={status}
						disabled={changed}
						onclick={() => {
							cancel();
							onselect(item.key);
						}}
					>
						<CheckIcon icon={item.icon} size={18} />
						{item.label}
						{#if status}<b aria-hidden="true">{marks[status]}</b>{/if}
					</button>
				{/each}
			</div>
		{/if}
	{/each}
</div>

<style>
	.map {
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		min-width: 0;
		isolation: isolate;
	}
	.viewport {
		max-height: min(46dvh, 26rem);
		overflow: auto;
		overscroll-behavior: contain;
	}
	.viewport.compact {
		max-height: 15rem;
	}
	.stage {
		margin-inline: auto;
		user-select: none;
		-webkit-user-select: none;
	}
	.body {
		position: relative;
	}
	.deciding {
		--detail-opacity: 0.34;
	}
	button {
		display: inline-flex;
		justify-content: center;
		align-items: center;
		box-sizing: border-box;
		padding: 0;
		border: 0;
		font: inherit;
		cursor: pointer;
		color: var(--accent-text);
		background: none;
	}
	.pin,
	.ghost {
		position: absolute;
		display: grid;
		place-items: center;
		translate: -50% -50%;
		border-radius: var(--radius-full);
	}
	.pin::before {
		position: absolute;
		content: '';
		width: var(--control-lg);
		height: var(--control-lg);
		border-radius: 50%;
	}
	.pin :global(svg) {
		position: absolute;
		pointer-events: none;
		overflow: visible;
	}
	.pin.editable {
		cursor: grab;
		touch-action: none;
		-webkit-touch-callout: none;
	}
	.pin[aria-disabled='true'] {
		cursor: default;
	}
	.pin.dragging {
		cursor: grabbing;
	}
	.pin:hover,
	.pin[aria-pressed='true'] {
		z-index: 1;
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.pin[aria-pressed='true'] :global(svg) {
		fill: var(--accent-soft);
	}
	.ghost {
		pointer-events: none;
		stroke-dasharray: 2 2;
		color: var(--text-3);
		opacity: 0.65;
	}
	.ghost :global(svg) {
		stroke-width: 1;
	}
	[data-status='defect'] {
		color: var(--danger-text);
	}
	[data-status='ok'] {
		color: var(--success-text);
	}
	[data-status='absent'],
	[data-status='skipped'] {
		color: var(--text-3);
	}
	.pin b {
		position: absolute;
		display: grid;
		place-items: center;
		width: var(--space-4);
		height: var(--space-4);
		bottom: calc(100% + var(--space-0-5));
		font-size: var(--text-sm);
		line-height: 1;
		box-shadow: inset 0 0 0 1px currentColor;
		border-radius: var(--radius-full);
		background: var(--surface);
	}
	.decision,
	.arrows {
		display: flex;
		gap: var(--space-1);
	}
	.decision {
		position: absolute;
		z-index: 2;
		translate: -50% -50%;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		box-shadow: var(--shadow-md);
		padding: var(--space-1);
	}
	.vertical {
		flex-direction: column;
	}
	.decision button,
	.arrows button {
		width: var(--control-lg);
		height: var(--control-lg);
		border-radius: var(--radius-md);
		background: var(--surface-3);
		color: var(--text-2);
		touch-action: manipulation;
	}
	.decision button:first-child {
		background: var(--accent);
		color: var(--on-accent);
	}
	.decision button:first-child:hover {
		background: var(--accent-hover);
	}
	.decision button:last-child:hover {
		background: var(--danger-soft);
		color: var(--danger-text);
	}
	.help,
	.surface {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-3);
		border-top: 1px solid var(--border);
		font-size: var(--text-sm);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.help span {
		flex: 1 1 11rem;
	}
	.arrows button {
		background: var(--surface);
		border: 1px solid var(--border-strong);
		color: var(--accent-text);
		font-size: var(--text-xl);
	}
	.surface button {
		gap: var(--space-1);
		border-radius: var(--radius-sm);
		padding: var(--space-1) var(--space-2);
		background: var(--surface);
		min-height: var(--control-md);
	}
	.surface button:hover,
	.surface button[aria-pressed='true'] {
		box-shadow: inset 0 0 0 1px var(--accent);
		background: var(--accent-soft);
	}
</style>
