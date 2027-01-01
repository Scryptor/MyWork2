<script lang="ts">
	import { onDestroy } from 'svelte';
	import Ban from '@lucide/svelte/icons/ban';
	import Upload from '@lucide/svelte/icons/upload';
	import Button from '#lib/ui/Button.svelte';
	import Raster from '#lib/labels/Raster.svelte';
	import { iconChoice, plain, presets } from './icons.js';
	import { readIcon } from './icon.js';

	let {
		value = '',
		inherited,
		showLegend = true,
		onupload,
		target,
		onchange,
		onbusy
	}: {
		value?: string;
		/** Передаётся только для ссылки мастерской. Пустая строка означает отсутствие общего значка. */
		inherited?: string;
		showLegend?: boolean;
		onupload?: (reading: Promise<void>) => void;
		target: object | string;
		onchange: (icon: string) => void;
		onbusy?: (busy: boolean) => void;
	} = $props();

	const name = $props.id();
	const shared = $derived(inherited === undefined ? null : iconChoice(inherited));
	const selected = $derived(iconChoice(value));
	const custom = $derived(selected.id === 'custom');
	const choices = $derived([
		...(shared ? [{ id: '', title: 'Из настроек ссылки', png: shared.png }] : []),
		{ ...plain, id: shared ? 'none' : '' },
		...presets,
		...(custom ? [selected] : [])
	]);
	const checked = $derived(shared && value === 'none' ? 'none' : selected.id);

	let input: HTMLInputElement;
	// Смена блока, слоя или формы, включая отмену по тому же адресу, отменяет чтение.
	const scope = $derived({ target });
	let pending = $state.raw<{ source: typeof scope }>();
	let error = $state.raw<{ source: typeof scope; message: string }>();
	const busy = $derived(pending?.source === scope);
	$effect(() => {
		const notify = onbusy;
		if (notify && busy) {
			notify(true);
			return () => notify(false);
		}
	});
	onDestroy(() => {
		pending = undefined;
	});

	async function upload(file: File) {
		const source = scope;
		const request = { source };
		pending = request;
		error = undefined;
		try {
			const icon = await readIcon(file);
			if (pending === request && source === scope) onchange(icon);
		} catch (e) {
			if (pending === request && source === scope)
				error = {
					source,
					message: e instanceof Error ? e.message : 'Не удалось загрузить значок.'
				};
		} finally {
			if (pending === request) pending = undefined;
		}
	}
</script>

<div class="icon-field">
	<fieldset role="radiogroup" aria-label="Значок QR-кода">
		{#if showLegend}<legend>Значок QR-кода</legend>{/if}
		{#each choices as icon (icon.id)}
			{@const fromLink = shared && icon.id === ''}
			<label class:inherited={fromLink}>
				<input
					type="radio"
					{name}
					value={icon.id}
					checked={checked === icon.id}
					aria-label={fromLink ? icon.title : undefined}
					aria-describedby={fromLink ? name + '-shared' : undefined}
					onkeydown={(e) => {
						if (e.key.startsWith('Arrow')) e.stopPropagation();
					}}
					onchange={() => {
						pending = undefined;
						error = undefined;
						if (icon.id !== 'custom') onchange(icon.id);
					}}
				/>
				<span class="sample" class:picture={!!icon.png}>
					{#if icon.png}
						<Raster png={icon.png} alt="" />
					{:else}
						<Ban size={16} aria-hidden="true" />
					{/if}
				</span>
				{icon.title}
				{#if fromLink && shared}
					<span class="detail" id={name + '-shared'}>{shared.title}</span>
				{/if}
			</label>
		{/each}
	</fieldset>
	<Button
		size="sm"
		icon={Upload}
		{busy}
		aria-describedby={name + '-hint'}
		onclick={() => input.click()}
	>
		{custom ? 'Заменить свой значок' : 'Загрузить свой значок'}
	</Button>
	<input
		bind:this={input}
		type="file"
		hidden
		aria-label="Файл значка QR-кода"
		accept="image/png,image/jpeg,image/webp,.png,.jpg,.jpeg,.webp"
		onchange={() => {
			const file = input.files?.[0];
			input.value = '';
			if (file) {
				const reading = upload(file);
				onupload?.(reading);
			}
		}}
	/>
	<span id={name + '-hint'}>PNG, JPEG или WebP до 5 МБ</span>
	{#if error?.source === scope}<span role="alert">{error.message}</span>{/if}
</div>

<style>
	.icon-field {
		display: grid;
		gap: var(--space-1-5);
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	fieldset {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 6.5rem), 1fr));
		min-width: 0;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		border: 0;
		color: var(--text-2);
	}
	legend {
		padding: 0;
		margin-bottom: var(--space-1);
		font-weight: 500;
	}
	label {
		display: flex;
		position: relative;
		align-items: center;
		gap: var(--space-1-5);
		padding: var(--space-1) var(--space-1-5);
		min-height: var(--control-md);
		border: 1px solid var(--border);
		border-radius: var(--radius-sm);
		overflow-wrap: anywhere;
	}
	label.inherited {
		grid-column: 1 / -1;
		flex-wrap: wrap;
	}
	.detail {
		margin-inline-start: auto;
		font-weight: 400;
		font-size: var(--text-xs);
	}
	label:hover {
		border-color: var(--accent);
	}
	label:has(:checked) {
		color: var(--accent-text);
		background: var(--accent-soft);
		border-color: var(--accent);
		font-weight: 600;
	}
	label:has(:focus-visible) {
		outline: 2px solid var(--focus);
		outline-offset: 1px;
	}
	input[type='radio'] {
		position: absolute;
		inset: 0;
		margin: 0;
		width: 100%;
		height: 100%;
		cursor: pointer;
		opacity: 0;
	}
	.sample {
		display: grid;
		place-items: center;
		width: var(--space-5);
		height: var(--space-5);
		flex: none;
	}
	.picture {
		background: var(--qr-background);
		border-radius: var(--radius-xs);
	}
	[role='alert'] {
		color: var(--danger-text);
	}
</style>
