<script lang="ts">
	import type { Component, Snippet } from 'svelte';
	import HelpHint from './HelpHint.svelte';

	let {
		title,
		icon: Icon,
		actions,
		help,
		region = false,
		children
	}: {
		title: string;
		icon?: Component;
		actions?: Snippet;
		/** «Что это?»: an icon right of the heading that opens the explanation. */
		help?: string | readonly string[];
		/** A named region (landmark) of the page: for the blocks one jumps between, as on the order card. */
		region?: boolean;
		children: Snippet;
	} = $props();

	const id = $props.id();
</script>

<section class="section" aria-labelledby={region ? id : undefined}>
	<header>
		<div class="heading">
			<h3 class:label-caps={!Icon} class:with-icon={!!Icon} {id}>
				{#if Icon}<span><Icon size={16} aria-hidden="true" /></span>{/if}
				{title}
			</h3>
			{#if help}<HelpHint {title} text={help} />{/if}
		</div>
		{#if actions}<div class="actions">{@render actions()}</div>{/if}
	</header>
	{@render children()}
</section>

<style>
	.section {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	header:has(.with-icon) {
		flex-wrap: wrap;
	}
	header:has(.with-icon) .actions,
	header:has(.with-icon) .actions :global(.btn) {
		min-width: 0;
	}
	.heading {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		min-width: 0;
	}
	h3 {
		margin: 0;
	}
	.with-icon {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-size: var(--text-md);
		font-weight: 600;
	}
	.with-icon span {
		display: inline-flex;
		color: var(--accent-text);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
	}
</style>
