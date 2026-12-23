<script lang="ts">
	import type { Snippet } from 'svelte';
	import { display } from '#lib/design/prefs.svelte.js';

	let {
		title,
		besideTitle,
		search,
		actions
	}: { title: string; besideTitle?: Snippet; search?: Snippet; actions?: Snippet } = $props();
</script>

<header class="topbar" class:compact={display.value.layoutWidth < 320}>
	<div class="title"><strong>{title}</strong>{@render besideTitle?.()}</div>
	<div class="search">{@render search?.()}</div>
	<div class="actions">{@render actions?.()}</div>
</header>

<style>
	/* The search is in the middle of the window when there is room: the side columns are equal. When
	   there is not, they grow with their content and the search shrinks (min-width 0), never over them. */
	.topbar {
		display: grid;
		grid-template-columns: 1fr minmax(0, var(--topbar-search-max)) 1fr;
		align-items: center;
		column-gap: var(--space-3);
		box-sizing: border-box;
		height: var(--topbar-height);
		padding: 0 var(--space-3);
		border-bottom: 1px solid var(--border);
		background: var(--surface);
	}
	.title {
		justify-self: start;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		white-space: nowrap;
	}
	.title strong {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.compact {
		column-gap: var(--space-1);
		padding-inline: var(--space-1);
	}
	.compact .title:has(> :global(:not(strong))) strong {
		display: none;
	}
	.search {
		display: flex;
		justify-content: center;
		min-width: 0;
	}
	.actions {
		justify-self: end;
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
</style>
