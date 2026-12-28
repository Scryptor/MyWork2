<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { SerialKind } from '$api/SerialKind';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		id,
		label,
		help,
		value = $bindable(''),
		kind = $bindable(null),
		ref = $bindable(null),
		disabled = false,
		oninput,
		onblur,
		suffix
	}: {
		id?: string;
		label: string;
		help?: readonly string[];
		value: string;
		kind: SerialKind | null;
		ref?: HTMLInputElement | null;
		disabled?: boolean;
		oninput?: (value: string) => void;
		onblur?: (event: FocusEvent) => void;
		suffix?: Snippet;
	} = $props();

	const uid = $props.id();
	const t = ru.devices;
	const kinds = ['imei', 'sn'] as const;
	const selected = $derived(app.serialKindSupported ? kind : null);
</script>

<Field {label} {help} id={id ?? uid}>
	{#snippet children(field)}
		<div class="row">
			{#if app.serialKindSupported}
				<div role="group" aria-label={t.serialKind} class="kinds">
					{#each kinds as option (option)}
						<Button
							size="sm"
							variant="ghost"
							{disabled}
							aria-pressed={option === selected}
							title={option === selected ? t.autoKind : undefined}
							onclick={() => (kind = option === selected ? null : option)}
							>{t.serialKinds[option]}</Button
						>
					{/each}
				</div>
			{/if}
			<div class="number">
				<TextInput
					id={field.id}
					autocomplete="off"
					placeholder={selected === 'imei'
						? t.enterImei
						: selected === 'sn'
							? t.enterSn
							: undefined}
					bind:value
					bind:ref
					{disabled}
					{oninput}
					{onblur}
					{suffix}
				/>
			</div>
		</div>
	{/snippet}
</Field>

<style>
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
	}
	.number {
		min-width: 0;
		flex: 1 1 15ch;
	}
	.kinds {
		display: inline-flex;
		border-radius: var(--radius-md);
		background: var(--surface-2);
		box-shadow: inset 0 0 0 1px var(--border-strong);
	}
	.kinds :global(.btn) {
		min-height: var(--control-md);
		font-size: var(--text-sm);
	}
	.kinds :global(.btn[aria-pressed='true']) {
		color: var(--accent-text);
		background: var(--accent-soft);
		border-color: var(--accent);
	}
</style>
