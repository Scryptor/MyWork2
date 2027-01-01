<!-- A plain list for phones that asks for more when its last item comes into view. -->
<script lang="ts" generics="T">
	import type { Snippet } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import EmptyState from './EmptyState.svelte';
	import Button from './Button.svelte';
	import Callout from './Callout.svelte';
	import Skeleton from './Skeleton.svelte';
	import type { RowId } from './table/types.js';

	let {
		items,
		ariaLabel,
		key,
		item,
		onendreached,
		loadError,
		onretry,
		loading = false,
		empty
	}: {
		items: T[];
		ariaLabel?: string;
		key: (t: T) => RowId;
		item: Snippet<[T]>;
		onendreached?: () => void;
		loadError?: string;
		onretry?: () => void;
		loading?: boolean;
		empty?: Snippet;
	} = $props();

	let list = $state<HTMLElement | null>(null);
	let requestedFor: T[] | null = null;

	// A new observer for every new last item and after loading: its first report tells whether the end
	// is already in view (a short list asks again until it fills the screen).
	$effect(() => {
		const page = items;
		const last = page.length > 0 ? list?.lastElementChild : null;
		if (
			!last ||
			loading ||
			loadError ||
			requestedFor === page ||
			!onendreached ||
			typeof IntersectionObserver === 'undefined'
		)
			return;
		const ask = onendreached;
		const observer = new IntersectionObserver(
			(entries) => {
				if (items === page && requestedFor !== page && entries.some((e) => e.isIntersecting)) {
					requestedFor = page;
					observer.disconnect();
					ask();
				}
			},
			{ rootMargin: '0px 0px 200px 0px' }
		);
		observer.observe(last);
		return () => observer.disconnect();
	});
</script>

<div
	class="list"
	role="list"
	bind:this={list}
	aria-label={ariaLabel}
	aria-busy={loading ? 'true' : undefined}
>
	{#each items as t (key(t))}
		<div class="item" role="listitem">{@render item(t)}</div>
	{/each}
</div>
{#if loading}
	<div class="loading" class:more={items.length > 0} aria-hidden="true">
		{#each [0, 1, 2] as i (i)}
			<Skeleton height="4.5rem" radius="md" />
		{/each}
	</div>
{:else if items.length === 0}
	{#if empty}{@render empty()}{:else}<EmptyState title={ru.table.empty} />{/if}
{:else if loadError}
	<Callout tone="danger">
		{loadError}
		{#snippet actions()}{#if onretry}<Button size="sm" onclick={onretry}>{ru.common.retry}</Button
				>{/if}{/snippet}
	</Callout>
{/if}

<style>
	.list,
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--list-gap, var(--space-2));
	}
	.loading.more {
		margin-top: var(--space-2);
	}
</style>
