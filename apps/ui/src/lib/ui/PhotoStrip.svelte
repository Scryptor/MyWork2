<!-- Device photos: thumbnails with a remove button, a «＋» tile while there is room, «3 из 10». -->
<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import X from '@lucide/svelte/icons/x';
	import type { Snippet } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import DropdownMenu, { type MenuItem } from './DropdownMenu.svelte';
	import Spinner from './Spinner.svelte';

	let {
		photos,
		max = 10,
		label = ru.media.photos,
		hideLabel = false,
		showAddLabel = false,
		pending = [],
		image,
		addItems,
		onadd,
		onremove,
		onopen
	}: {
		photos: { id: string; src: string; alt: string }[];
		/** The most photos; `null`: no limit and no counter. */
		max?: number | null;
		label?: string;
		hideLabel?: boolean;
		/** В пустом альбоме вместо плитки показываем кнопку с подписью. */
		showAddLabel?: boolean;
		/** Tiles of pictures still on their way up. */
		pending?: { id: string; name: string }[];
		/** Draws a picture itself (e.g. one that needs loading) in place of `<img src>`. */
		image?: Snippet<[{ id: string; src: string; alt: string }]>;
		/** «＋» opens this menu instead of calling `onadd`. */
		addItems?: MenuItem[];
		onadd?: () => void;
		onremove?: (id: string) => void;
		onopen?: (id: string) => void;
	} = $props();
</script>

<div class="strip" role="group" aria-label={label}>
	{#if !hideLabel || max !== null}
		<div class="head">
			{#if !hideLabel}<span class="label-caps">{label}</span>{/if}
			{#if max !== null}<span class="count num">{photos.length} {ru.media.of} {max}</span>{/if}
		</div>
	{/if}
	<ul class="tiles">
		{#each photos as photo (photo.id)}
			<li class="tile">
				{#if onopen}
					<button
						type="button"
						class="thumb"
						aria-label={image ? `${ru.media.openPhoto}: ${photo.alt}` : undefined}
						onclick={() => onopen(photo.id)}
					>
						{#if image}{@render image(photo)}{:else}<img src={photo.src} alt={photo.alt} />{/if}
					</button>
				{:else}
					<span class="thumb">
						{#if image}{@render image(photo)}{:else}<img src={photo.src} alt={photo.alt} />{/if}
					</span>
				{/if}
				{#if onremove}
					<button
						type="button"
						class="remove"
						aria-label="{ru.media.removePhoto}: {photo.alt}"
						onclick={() => onremove(photo.id)}
					>
						<X size={14} aria-hidden="true" />
					</button>
				{/if}
			</li>
		{/each}
		{#each pending as p (p.id)}
			<li class="tile" title={p.name}>
				<span class="thumb wait">
					<Spinner size="sm" label={ru.media.uploading} />
					<span class="wait-text">{ru.media.uploading}</span>
				</span>
			</li>
		{/each}
		{#if (onadd || addItems) && (max === null || photos.length < max)}
			<li class="tile" class:empty={showAddLabel}>
				{#if addItems}
					<DropdownMenu items={addItems} label={ru.media.addPhoto}>
						{#snippet trigger(props)}
							<button {...props} type="button" class="add" aria-label={ru.media.addPhoto}>
								<Plus size={20} aria-hidden="true" />
								{#if showAddLabel}{ru.media.addPhoto}{/if}
							</button>
						{/snippet}
					</DropdownMenu>
				{:else}
					<button type="button" class="add" aria-label={ru.media.addPhoto} onclick={onadd}>
						<Plus size={20} aria-hidden="true" />
						{#if showAddLabel}{ru.media.addPhoto}{/if}
					</button>
				{/if}
			</li>
		{/if}
	</ul>
</div>

<style>
	.strip {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.count {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.tiles {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
		padding: var(--space-1-5) 0 0;
		list-style: none;
	}
	.tile {
		position: relative;
		width: 4.5rem;
		height: 4.5rem;
	}
	.tile.empty {
		width: 100%;
		height: var(--card-min-height);
	}
	.empty .add {
		gap: var(--space-2);
		background: var(--surface-2);
		font: inherit;
		font-weight: 500;
	}
	.thumb {
		display: block;
		box-sizing: border-box;
		width: 100%;
		height: 100%;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
		overflow: hidden;
	}
	button.thumb {
		cursor: zoom-in;
	}
	/* Если индикатор сменится картинкой до отпускания мыши, нажатие останется на кнопке. */
	button.thumb :global(.note) {
		pointer-events: none;
	}
	.thumb :global(img),
	.thumb :global(.note) {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.wait {
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: var(--space-1);
	}
	.wait-text {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.remove {
		position: absolute;
		top: calc(-1 * var(--space-1-5));
		right: calc(-1 * var(--space-1-5));
		display: inline-flex;
		align-items: center;
		justify-content: center;
		box-sizing: border-box;
		width: 1.5rem;
		height: 1.5rem;
		padding: 0;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-full);
		background: var(--surface);
		color: var(--text-2);
		box-shadow: var(--shadow-sm);
		cursor: pointer;
	}
	/* A bigger target than the visible circle. */
	.remove::before {
		content: '';
		position: absolute;
		inset: calc(-1 * var(--space-1-5));
	}
	.remove:hover {
		background: var(--danger-soft);
		color: var(--danger-text);
	}
	.add {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		box-sizing: border-box;
		width: 100%;
		height: 100%;
		padding: 0;
		border: 1px dashed var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--surface);
		color: var(--text-2);
		cursor: pointer;
	}
	.add:hover {
		background: var(--surface-3);
		color: var(--text);
	}
	@media (pointer: coarse) {
		.tile {
			width: 5rem;
			height: 5rem;
		}
		/* 1.5rem + 2 × 0.625rem = 2.75rem. */
		.remove::before {
			inset: calc(-1 * (var(--space-2) + var(--space-0-5)));
		}
	}
</style>
