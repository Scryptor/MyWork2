<script lang="ts">
	import type { Snippet } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import Button from './Button.svelte';

	let {
		step,
		total,
		title,
		hint,
		progress = true,
		busy = false,
		onback,
		children,
		actions
	}: {
		step: number;
		total: number;
		title: string;
		hint?: string;
		progress?: boolean;
		busy?: boolean;
		onback?: () => void;
		children?: Snippet;
		actions?: Snippet;
	} = $props();

	let heading: HTMLHeadingElement;
	let previous: string | undefined;
	$effect(() => {
		const current = step + title;
		if (previous !== undefined && previous !== current) heading.focus();
		previous = current;
	});
</script>

<div class="wizard-step">
	<header aria-live="polite" aria-atomic="true">
		{#if progress}<div class="counter">
				<span>{ru.common.step(step, total)}</span>
				<div
					class="track"
					role="progressbar"
					aria-label={ru.common.step(step, total)}
					aria-valuemin={1}
					aria-valuemax={total}
					aria-valuenow={step}
				>
					{#each Array(total).keys() as i (i)}
						<span class:filled={i < step}></span>
					{/each}
				</div>
			</div>
		{/if}
		<h2 tabindex="-1" bind:this={heading}>{title}</h2>
		{#if hint}<p>{hint}</p>{/if}
	</header>
	{@render children?.()}
	{#if onback || actions}
		<div class="actions">
			{#if onback}<Button variant="ghost" disabled={busy} onclick={onback}>{ru.common.back}</Button
				>{/if}
			{@render actions?.()}
		</div>
	{/if}
</div>

<style>
	.wizard-step,
	header {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	header {
		gap: var(--space-2);
	}
	.counter,
	.actions,
	.track {
		display: flex;
		align-items: center;
	}
	.counter {
		gap: var(--space-3);
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--accent-text);
	}
	.track {
		gap: var(--space-1);
		width: var(--space-12);
		flex: 0 1 calc(2 * var(--space-12));
	}
	.track span {
		flex: 1;
		height: var(--space-1);
		border-radius: var(--radius-full);
		background: var(--surface-3);
	}
	.track .filled {
		background: var(--accent);
	}
	h2,
	p {
		margin: 0;
	}
	h2 {
		font-size: var(--text-lg);
		outline: none;
	}
	p {
		color: var(--text-2);
		line-height: 1.55;
	}
	.actions {
		gap: var(--space-2);
		flex-wrap: wrap;
		margin-top: var(--space-1);
	}
	.actions :global(button) {
		max-width: 100%;
		height: auto;
		min-height: var(--control-md);
		white-space: normal;
	}
</style>
