<script lang="ts">
	import { onDestroy } from 'svelte';
	import Ban from '@lucide/svelte/icons/ban';
	import Upload from '@lucide/svelte/icons/upload';
	import Button from '#lib/ui/Button.svelte';
	import Raster from '#lib/labels/Raster.svelte';
	import vk from '../../../../../crates/mw-qr/src/icons/vk.png?inline';
	import telegram from '../../../../../crates/mw-qr/src/icons/telegram.png?inline';
	import max from '../../../../../crates/mw-qr/src/icons/max.png?inline';
	import whatsapp from '../../../../../crates/mw-qr/src/icons/whatsapp.png?inline';
	import maps from '../../../../../crates/mw-qr/src/icons/yandex_maps.png?inline';
	import gis from '../../../../../crates/mw-qr/src/icons/2gis.png?inline';
	import { readIcon } from './icon.js';

	let {
		value = '',
		target,
		onchange,
		onbusy
	}: {
		value?: string;
		target: object;
		onchange: (icon: string) => void;
		onbusy?: (busy: boolean) => void;
	} = $props();

	const name = $props.id();
	const icons = [
		{ id: '', title: 'Без значка', src: '' },
		{ id: 'vk', title: 'ВКонтакте', src: vk },
		{ id: 'telegram', title: 'Telegram', src: telegram },
		{ id: 'max', title: 'MAX', src: max },
		{ id: 'whatsapp', title: 'WhatsApp', src: whatsapp },
		{ id: 'yandex_maps', title: 'Яндекс Карты', src: maps },
		{ id: '2gis', title: '2ГИС', src: gis }
	].map(({ id, title, src }) => ({ id, title, png: src.split(',')[1] }));
	const custom = $derived(value.startsWith('png:'));
	const choices = $derived(
		custom ? [...icons, { id: 'custom', title: 'Свой значок', png: value.slice(4) }] : icons
	);

	let input: HTMLInputElement;
	// Смена блока, слоя или формы, включая отмену по тому же адресу, отменяет чтение.
	const scope = $derived({ target });
	let pending = $state.raw<typeof scope>();
	let error = $state.raw<{ source: typeof scope; message: string }>();
	const busy = $derived(pending === scope);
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
		pending = source;
		error = undefined;
		try {
			const icon = await readIcon(file);
			if (pending === source && source === scope) onchange(icon);
		} catch (e) {
			if (pending === source && source === scope)
				error = {
					source,
					message: e instanceof Error ? e.message : 'Не удалось загрузить значок.'
				};
		} finally {
			if (pending === source) pending = undefined;
		}
	}
</script>

<div class="icon-field">
	<fieldset role="radiogroup" aria-label="Значок QR-кода">
		<legend>Значок QR-кода</legend>
		{#each choices as icon (icon.id)}
			<label>
				<input
					type="radio"
					{name}
					value={icon.id}
					checked={custom ? icon.id === 'custom' : value === icon.id}
					onkeydown={(e) => {
						if (e.key.startsWith('Arrow')) e.stopPropagation();
					}}
					onchange={() => {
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
			if (file) void upload(file);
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
