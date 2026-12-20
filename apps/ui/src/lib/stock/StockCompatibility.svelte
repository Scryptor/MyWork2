<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import X from '@lucide/svelte/icons/x';
	import { tick } from 'svelte';
	import type { StockCompatibleDevice as Device } from '$api/StockCompatibleDevice';
	import { orderValues } from '#lib/api/orders.js';
	import { stockDeviceValues } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { sameValue } from '#lib/orders/merge.js';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import { additionalDevices, deviceGroups, deviceName, suggestions } from './compatibility.js';
	import { MAX_TEXT_CHARS } from './fields.js';

	let {
		brand,
		model,
		brands,
		value,
		panel = false,
		readonly = false,
		error,
		onchange
	}: {
		brand: string;
		model: string;
		brands: string[];
		value: Device[];
		panel?: boolean;
		readonly?: boolean;
		error?: string;
		onchange: (next: Device[]) => void;
	} = $props();
	const t = ru.stock.compatibility;
	const brandId = $props.id();
	const modelsId = brandId + '-models';
	const primary = $derived({ brand: brand.trim(), model: model.trim() });
	const groups = $derived(deviceGroups(primary, value));
	let editing = $state(false);
	let initialBrand = $state('');
	let draftBrand = $state('');
	let models = $state('');
	let pickedModel = $state(false);
	let problem = $state('');

	function typeModels(text: string) {
		models = text;
		pickedModel = false;
	}

	async function start(selected = '') {
		initialBrand = selected;
		draftBrand = selected;
		typeModels('');
		problem = '';
		editing = true;
		await tick();
		document.getElementById(selected ? modelsId : brandId)?.focus();
	}

	function choices(field: 'brand' | 'model') {
		let found = $state.raw<string[]>([]);
		$effect(() => {
			found = [];
			if (!editing || readonly) return;
			const byBrand = field === 'model' ? draftBrand.trim() : undefined;
			const query = (field === 'model' ? models : draftBrand).trim();
			if (field === 'model' && (!byBrand || query.includes(','))) return;
			const controller = new AbortController();
			const signal = controller.signal;
			const stock = app.can('stock_view');
			const timer = setTimeout(async () => {
				const [positions, orders] = await Promise.all([
					stock ? stockDeviceValues({ query, brand: byBrand }, signal).catch(() => []) : [],
					byBrand ? orderValues('model', query, byBrand, signal).catch(() => []) : []
				]);
				if (!signal.aborted) found = [...positions, ...orders];
			}, 200);
			return () => {
				clearTimeout(timer);
				controller.abort();
			};
		});
		return () => found;
	}
	const stockBrands = choices('brand');
	const knownModels = choices('model');
	const brandItems = $derived(suggestions([...brands, ...stockBrands()]));
	const modelItems = $derived(suggestions(knownModels()));

	export function hasPending() {
		return !readonly && editing && (!!models.trim() || draftBrand.trim() !== initialBrand.trim());
	}

	export function commitPending() {
		if (!hasPending() || add()) return true;
		const brandLength = Array.from(draftBrand.trim()).length;
		document
			.getElementById(!brandLength || brandLength > MAX_TEXT_CHARS ? brandId : modelsId)
			?.focus();
		return false;
	}

	function add() {
		const nextBrand = draftBrand.trim();
		// Запятая в выбранном обозначении относится к одной модели.
		const added = (pickedModel ? [models] : models.split(','))
			.map((s) => s.trim())
			.filter(Boolean)
			.map((model) => ({ brand: nextBrand, model }));
		if (!nextBrand || !added.length) {
			problem = t.required;
			return false;
		}
		if (
			[nextBrand, ...added.map((d) => d.model)].some((s) => Array.from(s).length > MAX_TEXT_CHARS)
		) {
			problem = t.tooLong;
			return false;
		}
		const next = additionalDevices(primary, [...value, ...added]);
		if (next.length > 200) {
			problem = t.tooMany;
			return false;
		}
		editing = false;
		problem = '';
		if (!sameValue(next, value)) onchange(next);
		return true;
	}
</script>

{#snippet devices()}
	{#each groups as group (group.brand)}
		<div class="line">
			{#if group.brand}<span class="brand">{group.brand}</span>{/if}
			{#if group.main}<span>{group.main} <small>({t.main})</small></span>{/if}
			{#each group.extras as d (d.model)}
				<span class="model">
					<span>{d.model}</span>
					{#if !readonly}
						<button
							type="button"
							aria-label={t.remove(deviceName(d))}
							onclick={() => onchange(value.filter((other) => other !== d))}
							><X size={14} aria-hidden="true" /></button
						>
					{/if}
				</span>
			{/each}
			{#if !readonly && group.brand && !editing}
				<Button
					size="sm"
					variant="ghost"
					icon={Plus}
					aria-label={t.forBrand(group.brand)}
					onclick={() => void start(group.brand)}>{t.addModel}</Button
				>
			{/if}
		</div>
	{/each}
	{#if readonly && !value.length}<small>{t.empty}</small>{/if}
	{#if !readonly}
		{#if editing}
			<div class="inputs">
				<Combobox id={brandId} label={t.brand} items={brandItems} bind:value={draftBrand} />
				<Combobox
					id={modelsId}
					label={t.models}
					items={modelItems}
					bind:value={() => models, typeModels}
					onselect={() => {
						pickedModel = true;
					}}
					hint={t.hint}
					onenter={() => {
						add();
					}}
				/>
			</div>
			<div class="line">
				<Button size="sm" icon={Plus} onclick={() => add()}>{t.add}</Button>
				<Button
					size="sm"
					variant="ghost"
					onclick={() => {
						editing = false;
						problem = '';
					}}>{t.discard}</Button
				>
			</div>
		{:else}
			<div>
				<Button size="sm" variant="ghost" icon={Plus} onclick={() => void start()}
					>{t.addBrand}</Button
				>
			</div>
		{/if}
	{/if}
	{#if problem || error}<span class="error" role="alert">{problem || error}</span>{/if}
{/snippet}

{#if panel}
	{@render devices()}
{:else}
	<section aria-label={t.title}>
		<strong>{t.title}</strong>
		{@render devices()}
	</section>
{/if}

<style>
	section {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3);
		border-radius: var(--radius-md);
		background: var(--surface-2);
		font-size: var(--text-md);
		overflow-wrap: anywhere;
	}
	strong,
	.brand {
		font-weight: 600;
	}
	small {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.line {
		overflow-wrap: anywhere;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1-5) var(--space-2);
	}
	.model {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		padding-inline-start: var(--space-2);
		background: var(--accent-soft);
		color: var(--accent-text);
		border-radius: var(--radius-md);
		max-width: 100%;
		box-sizing: border-box;
	}
	.model:not(:has(button)) {
		padding: var(--space-1) var(--space-2);
	}
	.model button {
		display: grid;
		flex: none;
		place-items: center;
		width: var(--control-sm);
		height: var(--control-sm);
		padding: 0;
		background: transparent;
		border: 0;
		color: inherit;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	button:hover {
		background: var(--danger-soft);
		color: var(--danger-text);
	}
	button:focus-visible {
		outline: 2px solid var(--focus);
	}
	.inputs {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 10rem), 1fr));
		gap: var(--space-2);
	}
	.error {
		color: var(--danger-text);
		font-size: var(--text-sm);
	}
</style>
