<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import type { AddressChoice } from './access.svelte.js';
	let { choice, busy, ufw }: { choice: AddressChoice; busy: boolean; ufw: string } = $props();
	const t = ru.vps;
	const items = $derived(
		[...new Set(choice.choices.map((a) => a.address))].map((value) => ({ value, label: value }))
	);
</script>

<div class="address-choice">
	<strong>HTTPS · {choice.ip}:{choice.port}</strong>
	{#if items.length > 1}
		<Select
			label={t.bind}
			disabled={busy}
			{items}
			bind:value={() => choice.bind, (value) => choice.select(value)}
		/>
	{:else}<span>{t.bind} · {choice.bind}</span>{/if}
	{#if choice.bind}
		{#if !choice.all}
			<TextInput
				label={t.network}
				hint={t.networkHint}
				disabled={busy}
				bind:value={choice.source}
				error={choice.source && !choice.allowed ? t.networkError : undefined}
				autocomplete="off"
			/>
		{/if}
		<Checkbox label={t.all} bind:checked={choice.all} disabled={busy} />
		{#if choice.all}<Callout tone="warning">{t.allWarning}</Callout>{/if}
		{#if ufw === 'inactive'}<p>
				{choice.all ? 'Сетевой экран Ubuntu выключен.' : t.firewallOff}
			</p>{/if}
		{#if choice.ip !== choice.bind}<p>
				Если сервер за маршрутизатором, проверьте перенаправление порта. MyWork не меняет настройки
				маршрутизатора.
			</p>{/if}
	{/if}
</div>

<style>
	.address-choice {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		background: var(--surface-2);
		padding: var(--space-3);
		border-radius: var(--radius-md);
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
</style>
