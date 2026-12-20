<script lang="ts">
	import CircleHelp from '@lucide/svelte/icons/circle-help';
	import { networkAddress as t } from '#lib/i18n/network-address.js';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import RadioList from '#lib/ui/RadioList.svelte';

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
		<RadioList
			items={options}
			key={(option) => option.value}
			bind:value
			ariaLabel={t.group}
			{disabled}
		>
			{#snippet row(option)}<strong>{option.label}</strong>{/snippet}
		</RadioList>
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
</style>
