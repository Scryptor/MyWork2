<script lang="ts">
	import { onMount } from 'svelte';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { ru } from '#lib/i18n/ru.js';
	import type { Media } from '#lib/orders/photos.svelte.js';
	import AttachmentImage from '#lib/ui/AttachmentImage.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MobileTicketPanel from './MobileTicketPanel.svelte';

	let { media }: { media: Media } = $props();
	let open = $state(false);
	let active = false;
	const t = ru.mobilePhotos;

	export function show() {
		open = true;
	}

	// Сигнал не содержит ключей черновиков или номеров заказов. Каждая открытая форма
	// читает только свои снимки. Ответ на отзыв может прийти уже после ухода со страницы.
	function refresh() {
		if (active) void media.reload();
	}

	onMount(() => {
		active = true;
		const stop = watchListChanges('photo', refresh);
		return () => {
			active = false;
			stop();
		};
	});
</script>

<Dialog bind:open title={ru.intake.takeWithPhone} size="sm">
	{#if open && media.mobileTarget}
		<MobileTicketPanel target={media.mobileTarget} onclose={refresh} />
		{#if media.photos.length}
			<div class="photos">
				<span role="status">{t.photos(media.photos.length)}</span>
				{#each media.photos.slice(-3) as photo (photo.id)}
					<span class="thumb">
						<AttachmentImage
							id={photo.id}
							variant="thumb"
							alt={photo.caption || photo.name}
							missing={photo.missing}
						/>
					</span>
				{/each}
			</div>
		{/if}
	{/if}
	{#snippet footer()}
		<Button variant="primary" onclick={() => (open = false)}>{ru.camera.done}</Button>
	{/snippet}
</Dialog>

<style>
	.photos {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.thumb {
		display: block;
		height: var(--space-10);
		width: var(--space-10);
		overflow: hidden;
		border-radius: var(--radius-sm);
	}
	.thumb :global(img) {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
</style>
