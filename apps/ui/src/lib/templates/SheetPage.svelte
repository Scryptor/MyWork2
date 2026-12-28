<script lang="ts">
	import type { EditorPage } from '$api/EditorPage';
	import type { EditorRegion } from '$api/EditorRegion';
	import type { Template } from '$api/Template';
	import { ru } from '#lib/i18n/ru.js';
	import { blockLabel } from './editor.svelte.js';
	import { blockAt, type BlockPath } from './ops.js';
	import { onDestroy } from 'svelte';
	import { guideFor, selectedRegions, tableRegion, type SheetGuide } from './sheet-placement.js';
	import type { Delta } from './sheet-move.js';
	import { sheetBounds } from './sheet-bounds.js';
	import { sameTarget, sheetRegions, toSheetPoint, type SheetTarget } from './sheet-geometry.js';

	let {
		src,
		page,
		revision,
		enabled,
		onselect,
		onedit,
		ondrag,
		onhold,
		oncancel,
		guide = null,
		marginTarget,
		template,
		selected = null,
		alt = ru.templates.page
	}: {
		src: string;
		page: EditorPage;
		revision: number;
		enabled: boolean;
		onselect: (region: EditorRegion) => void;
		onedit?: (region: EditorRegion) => void;
		ondrag?: (region: EditorRegion, delta: Delta, drop: boolean) => void;
		onhold?: (active: boolean) => void;
		oncancel?: () => void;
		guide?: SheetGuide | null;
		template?: Template;
		selected?: SheetTarget | null;
		marginTarget?: BlockPath | 'page';
		alt?: string;
	} = $props();

	const t = ru.templates;
	let image: HTMLImageElement;
	const regions = $derived(enabled ? sheetRegions(page, template) : []);
	const highlights = $derived(selectedRegions(page, regions, selected));
	const guides = $derived(guide ? guideFor(page, guide, template) : []);
	const boundary = $derived(guide && guides.length ? guide.target.path : marginTarget);
	const bounds = $derived(
		template && boundary
			? sheetBounds(template, page, boundary === 'page' ? undefined : boundary)
			: []
	);
	const outlines = $derived(
		guides.length ? guides : highlights.map((r) => ({ rect: r.rect_mm, line: undefined }))
	);

	function label(r: EditorRegion) {
		const block = template && blockAt(template, r.path);
		const body = block?.body;
		const part = r.part;
		let name: string;
		if (part === 'label' || part === 'value') {
			const row = r.row!;
			const title = body?.type === 'fields' ? body.rows[row]?.label : null;
			name = [part === 'label' ? t.rowLabel : t.rowValue, t.fieldRow(row + 1), title]
				.filter(Boolean)
				.join(' · ');
		} else if (part === 'text') name = block ? blockLabel(block) : t.text;
		else if (part === 'signature_left' || part === 'signature_right') {
			const caption =
				body?.type === 'signatures' ? (part === 'signature_left' ? body.left : body.right) : null;
			name = [t.sheetPart[part], caption].filter(Boolean).join(' · ');
		} else name = body ? t.blockTypes[body.type] : t.sheetPart[part];
		return name + ' · ' + t.sheetRole[r.role];
	}

	function hit(event: MouseEvent, region: EditorRegion) {
		const { x, y } = toSheetPoint(
			event.clientX,
			event.clientY,
			image.getBoundingClientRect(),
			page
		);
		const hits = regions.filter(
			({ rect_mm: r }) => x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
		);
		hits.sort(
			(a, b) =>
				b.path.length - a.path.length ||
				a.rect_mm.width * a.rect_mm.height - b.rect_mm.width * b.rect_mm.height
		);
		return hits[0] ?? region;
	}

	let skipClick = false;
	function edit(event: KeyboardEvent | MouseEvent, region: EditorRegion) {
		if (!onedit || !enabled || !regions.includes(region) || event.defaultPrevented) return;
		if (event instanceof KeyboardEvent) {
			if (
				event.key !== 'Enter' ||
				event.repeat ||
				event.isComposing ||
				event.altKey ||
				event.ctrlKey ||
				event.metaKey ||
				event.shiftKey
			)
				return;
			event.preventDefault();
			onedit(region);
		} else if (!skipClick) onedit(hit(event, region));
	}

	function select(event: MouseEvent, region: EditorRegion) {
		if (!enabled || !regions.includes(region) || (event.detail && skipClick)) return;
		// В WebKit щелчок мышью не всегда передаёт фокус кнопке.
		(event.currentTarget as HTMLButtonElement).focus({ preventScroll: true });
		onselect(event.detail ? hit(event, region) : region);
	}

	// До отпускания указателя двигаем только контур, поэтому ни новая картинка,
	// ни строка подтверждения не меняют геометрию в середине жеста.
	let pointer: {
		id: number;
		target: EditorRegion;
		origin: { x: number; y: number };
		moving: boolean;
	} | null = null;
	function movesTable(region: EditorRegion) {
		return (
			selected?.part === 'block' &&
			region.row !== null &&
			sameTarget(selected, { ...region, part: 'block', row: null })
		);
	}
	function down(event: PointerEvent, region: EditorRegion) {
		if (pointer || event.button !== 0 || !event.isPrimary) return;
		skipClick = false;
		if (!enabled || !ondrag || !template) return;
		let target = hit(event, region);
		if (blockAt(template, target.path)?.body.type === 'typst_code') return;
		if (movesTable(target)) target = tableRegion(page, target) ?? target;
		const button = event.currentTarget as HTMLButtonElement;
		button.setPointerCapture(event.pointerId);
		onhold?.(true);
		pointer = {
			id: event.pointerId,
			target,
			origin: toSheetPoint(event.clientX, event.clientY, image.getBoundingClientRect(), page),
			moving: false
		};
	}
	function release() {
		pointer = null;
		onhold?.(false);
	}
	function move(event: PointerEvent, drop: boolean) {
		if (!pointer || event.pointerId !== pointer.id) return;
		if (!enabled || !ondrag) return cancel();
		const { origin, target } = pointer;
		const point = toSheetPoint(event.clientX, event.clientY, image.getBoundingClientRect(), page);
		const delta = { dx: point.x - origin.x, dy: point.y - origin.y, point };
		if (!pointer.moving && Math.hypot(delta.dx, delta.dy) < 0.1) {
			if (drop) release();
			return;
		}
		pointer.moving = true;
		skipClick = true;
		if (drop) release();
		ondrag(target, delta, drop);
	}
	function cancel(event?: PointerEvent) {
		if (!pointer || (event && event.pointerId !== pointer.id)) return;
		if (pointer.moving) oncancel?.();
		release();
	}
	onDestroy(cancel);
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key === 'Escape') cancel();
	}}
	onblur={() => cancel()}
/>
<div class="sheet">
	<img bind:this={image} {src} {alt} draggable="false" />
	{#key revision}
		{#each regions as region, i (i)}
			{@const r = region.rect_mm}
			{@const name = label(region)}
			<button
				type="button"
				aria-label={name}
				title={name}
				aria-pressed={!!selected && sameTarget(region, selected)}
				style:left={(100 * r.x) / page.width_mm + '%'}
				style:top={(100 * r.y) / page.height_mm + '%'}
				style:width={(100 * r.width) / page.width_mm + '%'}
				style:height={(100 * r.height) / page.height_mm + '%'}
				class:draggable={!!ondrag}
				class:selected={!!selected && (sameTarget(selected, region) || movesTable(region))}
				onpointerdown={(event) => down(event, region)}
				onpointermove={(event) => move(event, false)}
				onpointerup={(event) => move(event, true)}
				onpointercancel={cancel}
				onlostpointercapture={cancel}
				onclick={(event) => select(event, region)}
				ondblclick={(event) => edit(event, region)}
				onkeydown={(event) => edit(event, region)}
			></button>
		{/each}
		{#if outlines.length || bounds.length}
			<svg
				aria-hidden="true"
				class:invalid={guide?.invalid}
				viewBox="0 0 {page.width_mm} {page.height_mm}"
				preserveAspectRatio="none"
			>
				{#each bounds as { rect, columns }, index (index)}
					<path
						class="copy-boundary"
						d="M{rect.x} {rect.y}h{rect.width}v{rect.height}h{-rect.width}Z"
						vector-effect="non-scaling-stroke"
					/>
					{#each columns as c, j (j)}
						<path
							class="column-boundary"
							class:active={boundary !== 'page' && j === boundary?.[1]}
							d="M{c.x} {c.y}h{c.width}v{c.height}h{-c.width}Z"
							vector-effect="non-scaling-stroke"
						/>
					{/each}
				{/each}
				{#each outlines as { rect: r, line }, i (i)}
					<rect
						x={r.x}
						y={r.y}
						width={r.width}
						height={r.height}
						vector-effect="non-scaling-stroke"
					/>
					{#if line}
						<line
							x1={line.x}
							x2={line.x + line.width}
							y1={line.y}
							y2={line.y}
							vector-effect="non-scaling-stroke"
						/>
					{/if}
				{/each}
			</svg>
			{#each guides as { rect }, i (i)}
				<span
					class="verdict"
					aria-hidden="true"
					class:invalid={guide?.invalid}
					style:left={`clamp(0.7rem, ${(100 * (rect.x + rect.width)) / page.width_mm}%, 100% - 0.7rem)`}
					style:top={`clamp(0.7rem, ${(100 * rect.y) / page.height_mm}%, 100% - 0.7rem)`}
					>{guide?.invalid ? '×' : '✓'}</span
				>
			{/each}
		{/if}
	{/key}
</div>

<style>
	.sheet {
		position: relative;
	}
	img {
		display: block;
		width: 100%;
		height: auto;
		user-select: none;
	}
	button {
		position: absolute;
		padding: 0;
		border: 0;
		appearance: none;
		background: transparent;
		cursor: pointer;
		scroll-margin: var(--space-3);
	}
	button.draggable {
		cursor: grab;
	}
	button.draggable.selected {
		touch-action: none;
	}
	button.draggable:active {
		cursor: grabbing;
	}
	button:hover,
	button:focus-visible {
		background: color-mix(in srgb, var(--accent) 15%, transparent);
		outline: 1px solid var(--accent);
	}
	button:focus-visible {
		outline: 2px dashed var(--focus);
		outline-offset: 2px;
	}
	svg {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		pointer-events: none;
	}
	line {
		stroke: var(--accent-active);
		stroke-width: 3px;
	}
	.copy-boundary,
	.column-boundary {
		stroke: var(--accent-active);
		stroke-width: 1.5px;
		stroke-dasharray: 6 4;
		fill: none;
	}
	.column-boundary {
		stroke-dasharray: 2 3;
	}
	.column-boundary.active {
		fill: var(--accent);
		fill-opacity: 0.08;
	}
	.invalid .column-boundary.active {
		stroke: var(--danger);
	}
	.verdict {
		position: absolute;
		pointer-events: none;
		user-select: none;
		display: grid;
		place-items: center;
		width: 1.25rem;
		height: 1.25rem;
		border-radius: 50%;
		font-size: var(--text-md);
		font-weight: 700;
		transform: translate(-50%, -50%);
		background: var(--accent-active);
		color: var(--on-accent);
		box-shadow: var(--shadow-sm);
	}
	.verdict.invalid {
		background: var(--danger);
		color: var(--on-danger);
	}
	.invalid rect {
		stroke: var(--danger-text);
		fill: var(--danger-text);
	}
	rect {
		stroke: var(--accent-active);
		stroke-width: 2px;
		fill: var(--accent);
		fill-opacity: 0.12;
	}
</style>
