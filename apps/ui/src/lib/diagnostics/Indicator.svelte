<script lang="ts">
	import MonitorCheck from '@lucide/svelte/icons/monitor-check';
	import { ru } from '#lib/i18n/ru.js';
	import IconButton from '#lib/ui/IconButton.svelte';
	import { inbox, openDiagnostics } from './inbox.svelte.js';
	const label = $derived(
		ru.pcDiagnostics.incoming +
			(inbox.error
				? ' · не удалось обновить'
				: inbox.count === undefined
					? ''
					: ' · ' + inbox.count)
	);
</script>

{#if inbox.active}
	<div class="indicator">
		<IconButton icon={MonitorCheck} {label} onclick={() => openDiagnostics()} />
		{#if inbox.error || inbox.total}
			<span class:error={!!inbox.error} class="num" aria-hidden="true"
				>{inbox.error ? '!' : inbox.total}</span
			>
		{/if}
	</div>
{/if}

<style>
	.indicator {
		position: relative;
		display: flex;
	}
	span {
		position: absolute;
		top: calc(-1 * var(--space-1));
		right: calc(-1 * var(--space-1));
		min-width: 1rem;
		line-height: 1rem;
		text-align: center;
		padding: 0 var(--space-1);
		background: var(--accent);
		color: var(--on-accent);
		border-radius: var(--radius-full);
		font-size: var(--text-xs);
		font-weight: 600;
		pointer-events: none;
	}
	span.error {
		background: var(--danger);
		color: var(--on-danger);
	}
	:global([data-width='xs']) span {
		top: 0;
		right: 0;
	}
</style>
