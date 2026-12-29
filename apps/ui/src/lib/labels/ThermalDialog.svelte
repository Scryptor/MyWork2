<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import Tag from '@lucide/svelte/icons/tag';
	import type { LabelProfile } from '$api/LabelProfile';
	import type { LabelRequest } from '$api/LabelRequest';
	import type { LabelSource } from '$api/LabelSource';
	import { app } from '#lib/app/context.svelte.js';
	import { getStockItem } from '#lib/api/stock.js';
	import { labelCatalog, labelRolls } from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { savePdfBatch, printTarget } from '#lib/print/print.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Select from '#lib/ui/Select.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { type ThermalJob, canUseThermal } from './routing.svelte.js';
	import { failure, Station } from './printers.svelte.js';
	import { directions } from './forms.js';
	import Stage from './Stage.svelte';
	import Destination from './Destination.svelte';
	import './labels.css';
	let {
		job,
		code,
		copies,
		repeat,
		onclose,
		onstandard
	}: {
		job: ThermalJob;
		code?: string;
		copies?: number;
		repeat?: LabelRequest;
		onclose: () => void;
		onstandard?: () => void;
	} = $props();
	const source = untrack(() => job.source);
	const plan = untrack(() => job.plan);
	const same = sessionGuard();
	const permitted = $derived(
		canUseThermal() &&
			app.labelScope !== '' &&
			(!plan || (app.labelScope === plan.scope && app.labelUser === plan.user))
	);
	const first = untrack(() =>
		repeat ? 1 : source.kind === 'orders' ? (copies ?? printTarget('sticker').copies) : 1
	);
	const batch = $derived(source.kind === 'orders' && source.order_ids.length > 1);
	const title = untrack(() =>
		repeat
			? 'Повторить печать'
			: source.kind === 'orders'
				? source.order_ids.length > 1
					? 'Наклейки заказов'
					: 'Наклейка заказа №' + source.order_ids[0]
				: source.kind === 'stock'
					? 'Этикетка позиции'
					: source.kind === 'cells' && source.cell !== null
						? 'Наклейка ячейки'
						: 'Наклейки шкафа'
	);
	let profiles = $state.raw<LabelProfile[]>([]);
	let station = $state.raw<Station>();
	let error = $state(''),
		downloadError = $state(''),
		saving = $state(false),
		retry = $state(0);
	let portrait = $state(source.kind !== 'form' && source.portrait);
	let pages = $state(source.kind === 'orders' || source.kind === 'cells' ? source.pages : '');
	let itemName = $state('');
	let places = $state.raw<string[]>([]);
	let place = $state(source.kind === 'stock' ? (source.place ?? '') : '');
	let price = $state(source.kind === 'stock' ? source.price : null);
	let invalid = $state(false);
	const request = $derived.by<LabelSource>(() => {
		switch (source.kind) {
			case 'form':
				return source;
			case 'stock':
				return { ...source, place: place || null, price, portrait };
			default:
				return { ...source, pages, portrait };
		}
	});
	let live = true;
	onDestroy(() => {
		live = false;
	});
	$effect(() => {
		void retry;
		if (!permitted) return;
		const c = new AbortController();
		const scope = app.labelScope,
			user = app.labelUser;
		let work: Station | undefined;
		error = '';
		station = undefined;
		const active = () => live && !c.signal.aborted && same();
		async function init() {
			try {
				const [data, rolls, item] = await Promise.all([
					labelCatalog(c.signal),
					labelRolls(c.signal),
					source.kind === 'stock' ? getStockItem(source.item_id, c.signal) : null
				]);
				if (!active()) return;
				if (item) {
					itemName = item.display_name;
					places = Array.from(new Set(item.places.map((p) => p.code)));
				}
				profiles = [...data.profiles, ...rolls.map((r) => r.profile)];
				work = new Station(
					data,
					plan || repeat ? '' : 'mw.labels.printer.' + scope + '.' + user,
					repeat ? (repeat.printer?.id ?? 0) : plan?.id
				);
				await work.refresh();
				if (!active()) return;
				if (repeat) work.usePaper(repeat.profile);
				work.watch();
				station = work;
			} catch (e) {
				if (active()) error = failure(e);
			}
		}
		untrack(() => void init());
		return () => {
			c.abort();
			work?.dispose();
		};
	});
	async function pdf() {
		if (source.kind !== 'orders' || saving) return;
		saving = true;
		downloadError = '';
		try {
			await savePdfBatch('sticker', source.order_ids);
		} catch (e) {
			if (live && same()) downloadError = failure(e);
		} finally {
			saving = false;
		}
	}
</script>

<Dialog
	open
	{title}
	icon={Tag}
	size="lg"
	{onclose}
	description={repeat ? 'Проверьте данные и рулон. Выбрана одна копия.' : undefined}
>
	<div class="mw-labels">
		<div class="lbl-flow">
			{#if !permitted}
				<Callout tone="warning"
					>Термопечать недоступна. Проверьте настройки мастерской и права на печать этикеток.</Callout
				>
			{:else if error}
				<Callout tone="danger">{error}</Callout>
				<Button onclick={() => retry++}>Загрузить снова</Button>
			{:else if station}
				{@const work = station}
				<Destination station={work} {profiles} />
				{#if source.kind === 'stock'}
					<div class="item">
						<strong>{itemName}</strong><span class="lbl-muted"
							>Арт. {source.item_id} · Code 128</span
						>
					</div>
					<div class="lbl-grid">
						{#if places.length}
							<Select
								label="Место хранения"
								items={[
									{ value: '', label: 'Без ячейки' },
									...places.map((value) => ({ value, label: value }))
								]}
								bind:value={() => place, (v) => (place = v ?? '')}
							/>
						{/if}
						<MoneyInput
							label="Цена на этикетке"
							placeholder="Без цены"
							hint="Себестоимость и остаток не изменятся."
							bind:value={price}
							bind:invalid
						/>
					</div>
				{:else if source.kind === 'orders' && batch}
					<div class="batch">
						<strong>Заказов в партии · {source.order_ids.length}</strong>
						<p>{source.order_ids.map((id) => '№' + id).join(', ')}</p>
					</div>
				{:else if source.kind === 'cells'}
					<div class="lbl-sub">
						{#if code}{source.cell === null ? 'Шкаф' : 'Ячейка'} {code}{:else}Шкаф №{source.rack_id}{source.cell !==
							null
								? ' · полка ' + source.shelf + ' · ячейка ' + source.cell
								: ''}{/if}
					</div>
				{/if}
				{#if source.kind !== 'form'}
					<div class="lbl-row lbl-between">
						<SegmentedControl
							label="Ориентация"
							options={directions}
							bind:value={
								() => (portrait ? 'portrait' : 'landscape'), (v) => (portrait = v === 'portrait')
							}
						/>
						{#if batch || (source.kind === 'cells' && source.cell === null)}
							<div class="lbl-fill">
								<TextInput
									label="Страницы"
									placeholder="Все или 1,3-5"
									hint={batch
										? 'Номера в порядке списка, например 1,3-5'
										: 'Для шкафа с несколькими ячейками первая наклейка общая'}
									bind:value={pages}
								/>
							</div>
						{/if}
					</div>
				{/if}
				<Stage
					station={work}
					source={request}
					dialog
					initialCopies={first}
					issue={invalid
						? 'Проверьте цену'
						: source.kind === 'stock' && place && !places.includes(place)
							? 'Место хранения изменилось. Выберите ячейку заново.'
							: ''}
				/>
			{:else}<div role="status">Подготовка этикетки…</div>{/if}
			{#if downloadError}<Callout tone="danger">{downloadError}</Callout>{/if}
			{#if onstandard}
				<div class="lbl-row">
					{#if batch}
						<Button size="sm" variant="ghost" busy={saving} onclick={() => void pdf()}
							>Сохранить PDF всей партии</Button
						>
					{:else if source.kind === 'cells' || source.kind === 'orders'}
						<Button size="sm" variant="ghost" onclick={onstandard}
							>Обычный предпросмотр и PDF</Button
						>
					{/if}
				</div>
			{/if}
		</div>
	</div>
</Dialog>

<style>
	.item {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-3);
		align-items: baseline;
	}
	.batch p {
		font-variant-numeric: tabular-nums;
		margin: var(--space-1) 0 0;
		color: var(--text-2);
		font-size: var(--text-sm);
		max-height: 5rem;
		overflow: auto;
	}
</style>
