<script lang="ts">
	import CircleHelp from '@lucide/svelte/icons/circle-help';
	import { networkAddress as t } from '#lib/i18n/network-address.js';
	import Disclosure from '#lib/ui/Disclosure.svelte';

	let {
		options,
		device,
		value = $bindable(),
		disabled = false
	}: {
		options: { value: string; label: string }[];
		device: 'phone' | 'computer';
		value: string | null;
		disabled?: boolean;
	} = $props();

	const name = $props.id();
	const copy = $derived(t[device]);
	const first = $derived(options[0]);
	const address = $derived(first?.value.replace(/^https?:\/\//, '') ?? '');
	const port = $derived(address.match(/:(\d+)$/)?.[1]);
</script>

{#if first}
	<p>{copy.intro}</p>
	{#if options.length === 1}
		<strong>{first.label}</strong>
		<p>{t.single}</p>
	{:else}
		<p>{t.hint(copy.device, address.slice(0, address.lastIndexOf('.')))}</p>
		<div class="choices" role="radiogroup" aria-label={t.group}>
			{#each options as option (option.value)}
				<label class:selected={value === option.value}>
					<input type="radio" {name} value={option.value} {disabled} bind:group={value} />
					<strong>{option.label}</strong>
				</label>
			{/each}
		</div>
	{/if}
	{#if port && options.every((option) => option.value.endsWith(':' + port))}
		<p>{t.port(port)}</p>
	{/if}
	<Disclosure inset icon={CircleHelp} title={copy.title}>
		{#each copy.steps as step (step)}
			<p>{step}</p>
		{/each}
		<p>{t.retry} {options.length > 1 ? t.another : ''}</p>
	</Disclosure>
{:else}
	<p>{t.empty}</p>
{/if}

<style>
	p {
		margin: 0;
		color: var(--text-2);
	}
	strong {
		font-family: var(--font-mono);
		font-size: var(--text-lg);
		overflow-wrap: anywhere;
	}
	.choices {
		display: grid;
		gap: var(--space-2);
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
