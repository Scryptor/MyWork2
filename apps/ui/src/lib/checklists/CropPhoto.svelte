<script lang="ts">
	import { untrack } from 'svelte';
	import type { ChecklistPhoto } from '$api/ChecklistPhoto';
	import { attachmentUrl } from '#lib/api/attachments.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import { moveCrop, resizeCrop, whole, zoomCrop, type Corner } from './inspection.js';

	let {
		initial,
		oncancel,
		onapply
	}: { initial: ChecklistPhoto; oncancel: () => void; onapply: (value: ChecklistPhoto) => void } =
		$props();
	let photo = $state(untrack(() => ({ ...initial })));
	const url = untrack(() => attachmentUrl(initial.attachment_id, 'file'));
	let frame = $state<HTMLDivElement>();
	let loaded = $state(false);
	let failed = $state(false);
	let ratio = $state(1);
	const valid = $derived(loaded && !!photo.description.trim());
	const zoom = $derived(1 / Math.max(photo.width, photo.height));
	const corners: Record<Corner, string> = {
		nw: 'Верхний левый',
		ne: 'Верхний правый',
		sw: 'Нижний левый',
		se: 'Нижний правый'
	};
	let start: {
		point: Corner | null;
		x: number;
		y: number;
		photo: ChecklistPhoto;
		pointer: number;
	} | null = null;
	function drag(e: PointerEvent, point: Corner | null) {
		if (e.button !== 0 || start) return;
		(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
		start = { point, x: e.clientX, y: e.clientY, photo: { ...photo }, pointer: e.pointerId };
	}
	function move(e: PointerEvent) {
		if (!frame || start?.pointer !== e.pointerId) return;
		const box = frame.getBoundingClientRect();
		const dx = (e.clientX - start.x) / box.width,
			dy = (e.clientY - start.y) / box.height;
		photo = start.point
			? resizeCrop(start.photo, dx, dy, start.point)
			: moveCrop(start.photo, dx, dy);
	}
	function adjust(e: KeyboardEvent, corner: Corner | null) {
		const directions: Record<string, [number, number]> = {
			ArrowLeft: [-1, 0],
			ArrowRight: [1, 0],
			ArrowUp: [0, -1],
			ArrowDown: [0, 1]
		};
		const dir = directions[e.key];
		if (!dir) return;
		e.preventDefault();
		const step = e.shiftKey ? 0.1 : 0.01;
		photo = corner
			? resizeCrop(photo, dir[0] * step, dir[1] * step, corner)
			: moveCrop(photo, dir[0] * step, dir[1] * step);
	}
	function apply() {
		if (valid) onapply({ ...photo, description: photo.description.trim() });
	}
	$effect(() => submitShortcut(apply));
</script>

<Dialog open={true} title="Фото дефекта" size="xl" onclose={oncancel}>
	<div class="layout">
		<div class="canvas">
			{#await url}
				<span>{ru.common.loading}</span>
			{:then src}
				<div class="frame" bind:this={frame} style:--aspect={ratio}>
					<img
						{src}
						alt="Исходный снимок"
						draggable="false"
						onload={(e) => {
							const img = e.currentTarget as HTMLImageElement;
							ratio = img.naturalWidth / img.naturalHeight;
							loaded = true;
						}}
						onerror={() => (failed = true)}
					/>
					{#if loaded}
						<div
							class="crop"
							style:left={photo.x * 100 + '%'}
							style:top={photo.y * 100 + '%'}
							style:width={photo.width * 100 + '%'}
							style:height={photo.height * 100 + '%'}
						>
							<button
								class="pan"
								aria-label="Передвинуть рамку"
								onpointerdown={(e) => drag(e, null)}
								onpointermove={move}
								onlostpointercapture={() => (start = null)}
								onkeydown={(e) => adjust(e, null)}
							></button>
							{#each Object.keys(corners) as c (c)}
								{@const corner = c as Corner}
								<button
									class="handle {corner}"
									aria-label={corners[corner] + ' угол'}
									onpointerdown={(e) => drag(e, corner)}
									onpointermove={move}
									onlostpointercapture={() => (start = null)}
									onkeydown={(e) => adjust(e, corner)}
								></button>
							{/each}
						</div>
					{/if}
				</div>
				{#if failed}<span role="alert">{ru.media.missing}</span>{/if}
			{:catch}<span role="alert">{ru.media.missing}</span>{/await}
		</div>
		<div class="controls">
			{#if loaded}
				<strong>На печати</strong>
				{#await url then src}
					<div class="sample" style:--aspect={(ratio * photo.width) / photo.height}>
						<img
							{src}
							alt="Фрагмент для печати"
							style:width={100 / photo.width + '%'}
							style:left={(-100 * photo.x) / photo.width + '%'}
							style:top={(-100 * photo.y) / photo.height + '%'}
						/>
					</div>
				{/await}
				<div class="scale">
					<label
						>Масштаб <input
							type="range"
							min="1"
							max="12.5"
							step="0.1"
							value={zoom}
							oninput={(e) => (photo = zoomCrop(photo, e.currentTarget.valueAsNumber))}
						/></label
					>
					<span>×{zoom.toFixed(1)}</span>
				</div>
				<Button size="sm" icon={RotateCcw} onclick={() => (photo = { ...photo, ...whole })}
					>Весь снимок</Button
				>
				<p>Потяните за угол рамки или сдвиньте её на дефект. Оригинал останется в заказе.</p>
			{/if}
			<Textarea
				label="Описание дефекта"
				required
				maxlength={180}
				bind:value={photo.description}
				placeholder="Например, скол на правой грани у кнопки питания"
			/>
		</div>
	</div>
	{#snippet footer()}
		<Button onclick={oncancel}>{ru.common.cancel}</Button>
		<Button variant="primary" disabled={!valid} onclick={apply}>Применить</Button>
	{/snippet}
</Dialog>

<style>
	.layout {
		display: grid;
		grid-template-columns: minmax(0, 1fr) calc(var(--sidebar-width) + var(--space-12));
	}
	.canvas {
		background: var(--bg);
		display: grid;
		place-items: center;
		padding: var(--space-5);
		min-height: var(--sidebar-width);
	}
	.frame,
	.sample {
		position: relative;
		overflow: hidden;
		aspect-ratio: var(--aspect);
		width: min(100%, 56dvh * var(--aspect));
	}
	.frame > img {
		width: 100%;
		height: 100%;
		display: block;
		user-select: none;
	}
	.crop {
		position: absolute;
		box-shadow: 0 0 0 100vmax var(--scrim);
		outline: 2px solid var(--on-accent);
		outline-offset: -2px;
	}
	.pan,
	.handle {
		position: absolute;
		touch-action: none;
		padding: 0;
		border: 0;
		background: transparent;
	}
	.pan {
		inset: 0;
		cursor: move;
		border: 1px solid var(--accent);
	}
	.handle {
		width: var(--control-sm);
		height: var(--control-sm);
		max-width: 48%;
		max-height: 48%;
		display: flex;
	}
	.handle::before {
		content: '';
		display: block;
		width: var(--space-3);
		height: var(--space-3);
		max-width: 100%;
		max-height: 100%;
		background: var(--accent);
		border: 2px solid var(--on-accent);
		border-radius: var(--radius-xs);
	}
	.nw,
	.ne {
		top: 0;
		align-items: flex-start;
	}
	.sw,
	.se {
		bottom: 0;
		align-items: flex-end;
	}
	.nw,
	.sw {
		left: 0;
		justify-content: flex-start;
	}
	.ne,
	.se {
		right: 0;
		justify-content: flex-end;
	}
	.nw,
	.se {
		cursor: nwse-resize;
	}
	.sw,
	.ne {
		cursor: nesw-resize;
	}
	.controls {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-4);
		min-width: 0;
	}
	.sample {
		align-self: center;
		width: min(100%, 20dvh * var(--aspect));
		border-radius: var(--radius-sm);
	}
	.sample img {
		position: absolute;
		max-width: none;
		height: auto;
	}
	.scale,
	label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-variant-numeric: tabular-nums;
	}
	label,
	input {
		flex: 1;
		min-width: 0;
		accent-color: var(--accent);
	}
	p {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) .layout {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .frame {
		width: min(100%, 35dvh * var(--aspect));
	}
	:global([data-width='xs']) .controls {
		gap: var(--space-2);
	}
	:global([data-width='xs']) .sample {
		width: min(100%, 12dvh * var(--aspect));
	}
</style>
