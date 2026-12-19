<!-- Изменения подтверждаются для версии, которую видел сотрудник, через общую очередь карточки. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import { errorReason } from '#lib/api/client.js';
	import { saveStockBalance, transferStock } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { balanceText as t } from './balance-text.js';
	import type { StockEditor } from './editor.svelte.js';
	import { MAX_STOCK_QUANTITY, STOCK_FIELDS } from './fields.js';
	import { balanceRows, pointName, reducedCells } from './places.js';

	let {
		open = $bindable(true),
		editor,
		transfer,
		assign = false,
		initialPoint
	}: {
		open: boolean;
		editor: StockEditor;
		transfer: boolean;
		assign?: boolean;
		initialPoint?: number;
	} = $props();

	let snapshot = $state.raw(untrack(() => editor.item));
	const rows = $derived(balanceRows(snapshot));
	const active = $derived(app.points.filter((p) => !p.archived).map((p) => p.id));
	const sources = $derived(
		rows
			.filter((b) => b.quantity > 0)
			.map((b) => ({
				value: b.service_point_id ?? 0,
				label: ru.stock.places.line(pointName(app.points, b.service_point_id), b.quantity)
			}))
	);
	const choices = $derived(
		[...active, 0].map((id) => ({
			value: id,
			label: pointName(app.points, id)
		}))
	);
	let point = $state(0);
	let to = $state<number | null>(null);
	let quantity = $state(0);
	let invalidQuantity = $state(false);
	let override = $state(false);
	let threshold = $state(0);
	let invalidThreshold = $state(false);
	let busy = $state(false);
	let problem = $state('');
	const destinations = $derived(choices.filter((c) => c.value !== point));
	const balance = $derived(rows.find((b) => (b.service_point_id ?? 0) === point));
	const current = $derived(balance?.quantity ?? 0);
	const free = $derived(balance?.unplaced ?? 0);
	const available = $derived(assign ? free : current);
	const removed = $derived((transfer ? quantity : current - quantity) - free);
	const allowed = $derived(
		!invalidQuantity &&
			!invalidThreshold &&
			(transfer
				? sources.some((s) => s.value === point) &&
					destinations.some((d) => d.value === to) &&
					quantity > 0 &&
					quantity <= available
				: choices.some((c) => c.value === point) &&
					snapshot.quantity - current + quantity <= MAX_STOCK_QUANTITY)
	);

	function selectPoint(id: number | null) {
		if (id === null) return;
		point = id;
		invalidQuantity = false;
		invalidThreshold = false;
		quantity = assign ? free : transfer ? 1 : current;
		override = balance?.restock_threshold != null;
		threshold = balance?.restock_threshold ?? snapshot.restock_threshold;
		if (to === point) to = null;
		problem = '';
	}

	function reset(preferred?: number) {
		// При конфликте назначение никогда не переключается на чужую точку.
		if (assign) return selectPoint(0);
		const ids = transfer ? sources.map((s) => s.value) : active;
		const candidate = [preferred, app.point, ...rows.map((b) => b.service_point_id), ids[0]];
		selectPoint(
			candidate.find((id) => id != null && (ids.includes(id) || (!transfer && id === 0))) ?? 0
		);
	}

	untrack(() => reset(initialPoint));
	$effect(() => {
		if (open) return submitShortcut(() => void submit());
	});

	async function submit() {
		if (busy || !allowed) return;
		busy = true;
		problem = '';
		const { id, version } = snapshot;
		try {
			if (transfer) {
				if (to === null) return;
				const body = { version, from: point, to, quantity };
				await editor.run(() => transferStock(id, body), { expectedVersion: version });
			} else {
				const body = {
					version,
					service_point_id: point,
					quantity,
					restock_threshold: point && override ? threshold : null
				};
				await editor.run(() => saveStockBalance(id, body), { expectedVersion: version });
			}
			open = false;
		} catch (e) {
			if (isConflict(e)) {
				snapshot = editor.item;
				to = null;
				reset(point);
				problem = t.changed;
			} else problem = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog
	bind:open
	title={assign ? t.assignTitle : transfer ? t.transfer : t.edit}
	dismissible={!busy}
>
	<form
		onsubmit={(e) => {
			e.preventDefault();
			void submit();
		}}
	>
		<strong>{snapshot.display_name}</strong>
		{#if !assign}
			<Select
				label={transfer ? t.from : ru.stock.map.rack.point}
				items={transfer ? sources : choices}
				disabled={busy}
				bind:value={() => point, selectPoint}
			/>
		{/if}
		{#if transfer}
			<Select
				label={t.to}
				items={destinations}
				placeholder={t.pickTarget}
				disabled={busy}
				bind:value={to}
			/>
		{/if}
		<QuantityInput
			label={STOCK_FIELDS.quantity}
			strict
			bind:invalid={invalidQuantity}
			min={transfer ? 1 : 0}
			max={transfer ? Math.max(1, available) : MAX_STOCK_QUANTITY - snapshot.quantity + current}
			hint={assign ? t.assignHint(free) : t.available(current, free)}
			disabled={busy || (transfer && !available)}
			bind:value={quantity}
		/>
		{#if transfer}
			<p>{t.transferHint}</p>
		{:else if point}
			<Checkbox
				label={t.ownThreshold}
				disabled={busy}
				bind:checked={
					() => override,
					(v) => {
						override = v;
						invalidThreshold = false;
					}
				}
			/>
			{#if override}
				<QuantityInput
					label={STOCK_FIELDS.restock_threshold}
					strict
					bind:invalid={invalidThreshold}
					max={MAX_STOCK_QUANTITY}
					help={ru.help.stock.threshold}
					disabled={busy}
					bind:value={threshold}
				/>
			{:else}
				<p>{t.inherited(snapshot.restock_threshold)}</p>
			{/if}
		{/if}
		{#if !invalidQuantity && removed > 0}
			<Callout tone="warning">{t.reduce(reducedCells(snapshot, point, removed))}</Callout>
		{/if}
		{#if problem}<p class="error" role="alert">{problem}</p>{/if}
		<div class="actions">
			<Button onclick={() => (open = false)} disabled={busy}>{ru.common.cancel}</Button>
			<Button type="submit" variant="primary" {busy} disabled={!allowed}
				>{assign ? t.assign : transfer ? t.move : ru.stock.map.rack.save}</Button
			>
		</div>
	</form>
</Dialog>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	strong {
		overflow-wrap: anywhere;
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.error {
		color: var(--danger-text);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
