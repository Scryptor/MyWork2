<script lang="ts">
	import type { EditorPage } from '$api/EditorPage';
	import type { EditorRegion } from '$api/EditorRegion';
	import type { Template } from '$api/Template';
	import { ru } from '#lib/i18n/ru.js';
	import { blockLabel } from './editor.svelte.js';
	import { blockAt } from './ops.js';
	import { sameTarget, sheetRegions, toSheetPoint, type SheetTarget } from './sheet-geometry.js';

	let {
		src,
		page,
		revision,
		enabled,
		onselect,
		template,
		selected = null,
		alt = ru.templates.page
	}: {
		src: string;
		page: EditorPage;
		revision: number;
		enabled: boolean;
		onselect: (region: EditorRegion) => void;
		template?: Template;
		selected?: SheetTarget | null;
		alt?: string;
	} = $props();

	const t = ru.templates;
	let image: HTMLImageElement;
	const regions = $derived(enabled ? sheetRegions(page, template) : []);
	const highlights = $derived(regions.filter((r) => selected && sameTarget(selected, r)));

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

	function select(event: MouseEvent, region: EditorRegion) {
		if (!enabled || !regions.includes(region)) return;
		// Клавиатурный выбор адресует саму кнопку, у него нет координат на листе.
		if (!event.detail) return onselect(region);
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
		onselect(hits[0] ?? region);
	}
</script>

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
				onclick={(event) => select(event, region)}
			></button>
		{/each}
		{#if highlights.length}
			<svg
				aria-hidden="true"
				viewBox="0 0 {page.width_mm} {page.height_mm}"
				preserveAspectRatio="none"
			>
				{#each highlights as { rect_mm: r }, i (i)}
					<rect
						x={r.x}
						y={r.y}
						width={r.width}
						height={r.height}
						vector-effect="non-scaling-stroke"
					/>
				{/each}
			</svg>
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
	rect {
		stroke: var(--accent-active);
		stroke-width: 2px;
		fill: var(--accent);
		fill-opacity: 0.12;
	}
</style>
