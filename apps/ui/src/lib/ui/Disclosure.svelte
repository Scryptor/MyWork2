<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import type { Component, Snippet } from 'svelte';

	let {
		title,
		icon: Icon,
		meta,
		summary,
		inset = false,
		expanded = $bindable(false),
		children
	}: {
		title: string;
		icon: Component;
		meta?: string;
		summary?: Snippet;
		/** Контейнер уже задаёт боковые отступы. */
		inset?: boolean;
		expanded?: boolean;
		children: Snippet;
	} = $props();

	const id = $props.id();
</script>

<section class:inset aria-label={title}>
	<h3>
		<button
			type="button"
			aria-label={title}
			aria-expanded={expanded}
			aria-controls={id}
			aria-describedby={summary ? `${id}-summary` : meta ? `${id}-meta` : undefined}
			onclick={() => (expanded = !expanded)}
		>
			<span class="icon"><Icon size={16} aria-hidden="true" /></span>
			<span class="text">
				{#if summary}
					<span id="{id}-summary">{@render summary()}</span>
				{:else}
					{title}
				{/if}
				{#if meta}<span class="meta num" id="{id}-meta">{meta}</span>{/if}
			</span>
			<span class="arrow" class:expanded><ChevronDown size={16} aria-hidden="true" /></span>
		</button>
	</h3>
	<div {id} hidden={!expanded}>
		{@render children()}
	</div>
</section>

<style>
	section {
		padding-inline: var(--space-3);
	}
	.inset {
		padding-inline: 0;
	}
	.inset button,
	.inset div:not([hidden]) {
		padding-bottom: 0;
	}
	h3 {
		margin: 0;
		font: inherit;
	}
	button,
	.text {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	button {
		width: 100%;
		min-height: var(--control-lg);
		padding: var(--space-2) 0;
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: var(--text);
		text-align: left;
		font: inherit;
		font-weight: 600;
		cursor: pointer;
	}
	.text {
		flex: 1;
		justify-content: space-between;
		overflow-wrap: anywhere;
	}
	.meta {
		font-size: var(--text-sm);
		font-weight: 400;
		color: var(--text-3);
		text-align: right;
	}
	.icon,
	.arrow {
		display: inline-flex;
		flex: none;
	}
	.icon,
	button:hover .arrow {
		color: var(--accent-text);
	}
	.arrow {
		color: var(--text-3);
	}
	.expanded {
		transform: rotate(180deg);
	}
	div:not([hidden]) {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding-bottom: var(--space-3);
	}
</style>
