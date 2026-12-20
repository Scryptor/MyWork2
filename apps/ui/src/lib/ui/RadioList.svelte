<script lang="ts" generics="Item, Key extends number | string">
	import type { Snippet } from 'svelte';

	let {
		items,
		key,
		value = $bindable(),
		label,
		ariaLabel,
		disabled = false,
		row
	}: {
		items: readonly Item[];
		key: (item: Item) => Key;
		value: Key | null | undefined;
		disabled?: boolean;
		row: Snippet<[Item]>;
	} & ({ label: string; ariaLabel?: string } | { label?: never; ariaLabel: string }) = $props();
	const name = $props.id();
</script>

<fieldset role="radiogroup" aria-label={ariaLabel ?? label} {disabled}>
	{#if label}<legend>{label}</legend>{/if}
	{#each items as item (key(item))}
		{@const id = key(item)}
		<label class:selected={value === id}>
			<input type="radio" {name} value={id} {disabled} bind:group={value} />
			{@render row(item)}
		</label>
	{/each}
</fieldset>

<style>
	fieldset {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		min-width: 0;
		gap: var(--space-2);
		border: 0;
		padding: 0;
		margin: 0;
	}
	legend {
		padding: 0;
		margin-bottom: var(--space-2);
		font-weight: 600;
	}
	label {
		display: flex;
		gap: var(--space-3);
		align-items: center;
		min-height: var(--control-lg);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		cursor: pointer;
		overflow-wrap: anywhere;
	}
	input {
		margin: 0;
		flex: none;
		accent-color: var(--accent);
		cursor: inherit;
	}
	label:has(:disabled) {
		cursor: default;
	}
	label:has(:focus-visible) {
		outline: 2px solid var(--focus);
		outline-offset: 1px;
	}
	label:hover:has(:enabled),
	label.selected {
		border-color: var(--accent);
	}
	label.selected {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
</style>
