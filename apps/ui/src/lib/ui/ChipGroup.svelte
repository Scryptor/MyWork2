<script lang="ts">
	import HelpHint from './HelpHint.svelte';

	let {
		selected = $bindable([]),
		options,
		label,
		help
	}: {
		selected: string[];
		options: string[];
		label: string;
		/** «Что это?»: an icon at the end of the row (the group has no visible title), named by `label`. */
		help?: string | readonly string[];
	} = $props();

	function toggle(o: string) {
		selected = selected.includes(o) ? selected.filter((x) => x !== o) : [...selected, o];
	}
</script>

<div class="chips" role="group" aria-label={label}>
	{#each options as o (o)}
		<button
			type="button"
			class="chip"
			aria-pressed={selected.includes(o)}
			onclick={() => toggle(o)}
		>
			{o}
		</button>
	{/each}
	{#if help}<span class="help"><HelpHint title={label} text={help} /></span>{/if}
</div>

<style>
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.chip {
		box-sizing: border-box;
		height: var(--control-sm);
		padding: 0 var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-full);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		font-size: var(--text-md);
		cursor: pointer;
	}
	.chip:hover {
		background: var(--surface-3);
	}
	.chip[aria-pressed='true'] {
		background: var(--accent-soft);
		border-color: var(--accent);
		color: var(--accent-text);
	}
	.help {
		display: inline-flex;
		align-items: center;
	}
	@media (pointer: coarse) {
		.chip {
			min-height: var(--control-md);
			font-size: max(16px, var(--text-lg));
		}
	}
</style>
