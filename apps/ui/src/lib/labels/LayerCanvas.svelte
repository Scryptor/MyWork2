<script lang="ts">
	import { onDestroy } from 'svelte';
	import { handles, moveBox, changeBox, layerTitle, type Box, type Handle } from './editor.js';
	import type { LabelDocument } from './document.svelte.js';
	import type { LabelPreview } from '$api/LabelPreview';
	let {
		doc,
		page,
		problems
	}: { doc: LabelDocument; page: LabelPreview | null; problems: number[] } = $props();
	let surface = $state<HTMLElement>();
	let drag = $state.raw<{
		id: number;
		x: number;
		y: number;
		k: number;
		box: Box;
		handle?: Handle;
	} | null>(null);
	const paper = $derived(doc.value);
	const factor = $derived(
		page ? Math.min(page.width / paper.width, page.height / paper.height) : 1
	);
	const ax = $derived(page ? (factor * paper.width) / page.width : 1);
	const ay = $derived(page ? (factor * paper.height) / page.height : 1);
	const names: Record<Handle, string> = {
		nw: 'слева сверху',
		n: 'сверху',
		ne: 'справа сверху',
		e: 'справа',
		se: 'справа снизу',
		s: 'снизу',
		sw: 'слева снизу',
		w: 'слева'
	};
	function start(e: PointerEvent, i: number, h?: Handle) {
		if (drag || !surface || e.button !== 0 || !e.isPrimary) return;
		e.preventDefault();
		const el = e.currentTarget as HTMLButtonElement;
		el.focus({ preventScroll: true });
		el.setPointerCapture(e.pointerId);
		doc.select(i);
		const k = surface.getBoundingClientRect().width / paper.width;
		drag = { id: e.pointerId, x: e.clientX, y: e.clientY, box: paper.layers[i]!, handle: h, k };
		doc.start();
	}
	function motion(e: PointerEvent) {
		if (!drag || drag.id !== e.pointerId) return;
		const { x, y, box, k, handle } = drag;
		const dx = (e.clientX - x) / k,
			dy = (e.clientY - y) / k;
		doc.drag(
			handle ? changeBox(paper, box, handle, dx, dy) : moveBox(paper, box, dx, dy, !e.altKey)
		);
	}
	function end(e: PointerEvent, cancel = false) {
		if (!drag || drag.id !== e.pointerId) return;
		drag = null;
		doc.stop(cancel);
	}
	function pos(b: Box) {
		return (
			'left:' +
			(b.x * 100) / paper.width +
			'%;top:' +
			(b.y * 100) / paper.height +
			'%;width:' +
			(b.w * 100) / paper.width +
			'%;height:' +
			(b.h * 100) / paper.height +
			'%'
		);
	}
	onDestroy(() => {
		if (drag) doc.stop(true);
	});
</script>

<div
	class="canvas"
	role="group"
	aria-label="Слои на этикетке"
	bind:this={surface}
	style:width={100 * ax + '%'}
	style:height={100 * ay + '%'}
	style:left={(1 - ax) * 50 + '%'}
	style:top={(1 - ay) * 50 + '%'}
	onpointermove={motion}
	onpointerup={(e) => end(e)}
	onpointercancel={(e) => end(e, true)}
	onlostpointercapture={(e) => end(e, true)}
>
	{#if drag && doc.current}
		{@const c = doc.current}
		{#if Math.abs(c.x * 2 + c.w - paper.width) < 0.0001}<div class="vertical"></div>{/if}
		{#if Math.abs(c.y * 2 + c.h - paper.height) < 0.0001}<div class="horizontal"></div>{/if}
	{/if}
	{#each paper.layers as layer, i (i)}
		{#if !layer.hidden}
			<button
				type="button"
				class="layer"
				class:selected={doc.selected === i}
				class:problem={problems.includes(i)}
				class:thin={layer.kind === 'line'}
				aria-label={'Слой ' + (i + 1) + ' · ' + layerTitle(layer)}
				aria-pressed={doc.selected === i}
				style={pos(layer)}
				style:z-index={paper.layers.length - i}
				onpointerdown={(e) => start(e, i)}
				onclick={() => doc.select(i)}
			></button>
		{/if}
	{/each}
	{#if doc.current && !doc.current.hidden}
		<div class="handles" style={pos(doc.current)}>
			{#each handles as handle (handle)}
				<button
					type="button"
					class="handle {handle}"
					aria-label={'Изменить размер ' + names[handle]}
					style:cursor={handle + '-resize'}
					style:left={handle.includes('w') ? '0' : handle.includes('e') ? '100%' : '50%'}
					style:top={handle.includes('n') ? '0' : handle.includes('s') ? '100%' : '50%'}
					onpointerdown={(e) => start(e, doc.selected, handle)}
				></button>
			{/each}
		</div>
	{/if}
</div>

<style>
	.canvas,
	.layer,
	.handles,
	.handle,
	.horizontal,
	.vertical {
		position: absolute;
	}
	.canvas {
		isolation: isolate;
	}
	.layer,
	.handle {
		padding: 0;
		box-sizing: border-box;
		touch-action: none;
		user-select: none;
		background: transparent;
		border: none;
	}
	.layer {
		cursor: move;
	}
	.layer.thin:after {
		content: '';
		position: absolute;
		inset: -0.25rem 0;
	}
	.layer:hover {
		outline: 1px dashed var(--accent);
	}
	.layer.selected {
		outline: 2px solid var(--accent);
	}
	.layer.problem {
		outline: 2px solid var(--danger);
	}
	.handles {
		pointer-events: none;
		z-index: 102;
	}
	.handle {
		width: 1rem;
		height: 1rem;
		pointer-events: auto;
		transform: translate(-50%, -50%);
		display: grid;
		place-items: center;
	}
	.handle:before {
		content: '';
		width: 0.55rem;
		height: 0.55rem;
		border: 1.5px solid var(--accent);
		background: var(--qr-background);
		border-radius: var(--radius-sm);
	}
	.vertical,
	.horizontal {
		pointer-events: none;
		border-color: var(--accent);
		z-index: 101;
	}
	.horizontal {
		left: 0;
		right: 0;
		top: 50%;
		border-top: 1px dashed var(--accent);
	}
	.vertical {
		top: 0;
		bottom: 0;
		left: 50%;
		border-left: 1px dashed var(--accent);
	}
	@media (pointer: coarse) {
		.handle {
			width: 1.6rem;
			height: 1.6rem;
		}
		.handle:before {
			width: 0.7rem;
			height: 0.7rem;
		}
	}
</style>
