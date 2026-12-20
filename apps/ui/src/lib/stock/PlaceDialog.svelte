<!-- «Положить…» / «Переложить…» (plan 8.6): the cell and the quantity of a position; or, from the panel of a
     cell (`here`), the position to lay into that cell. The action is the caller's (`onsubmit`): the panel of
     a position runs it through its editor. A refused quantity (`places_exceed`) is explained by the position
     as it is now. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import type { StockCellRef } from '$api/StockCellRef';
	import type { StockItem } from '$api/StockItem';
	import type { StockPlace } from '$api/StockPlace';
	import type { StockRack } from '$api/StockRack';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { listStock } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { uncertainWrite } from '#lib/orders/write-context.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { balanceText } from './balance-text.js';
	import { cellOptions, exceedText, pointName, sameCell, unplacedSources } from './places.js';

	let {
		open = $bindable(false),
		mode,
		racks,
		item,
		sourcePoint,
		from,
		cell,
		onsubmit,
		reload
	}: {
		open: boolean;
		mode: 'put' | 'move' | 'here';
		racks: StockRack[];
		/** `put` and `move`: the position. */
		item?: StockItem;
		/** «Положить» в строке конкретной точки. */
		sourcePoint?: number;
		/** `move`: the place the units are taken from. */
		from?: StockPlace;
		/** `here`: the cell is given, the position is chosen. */
		cell?: { ref: StockCellRef; code: string };
		onsubmit: (
			item: StockItem,
			ref: StockCellRef,
			quantity: number,
			source?: number
		) => Promise<void>;
		/** Остатки после отказа или потери ответа. */
		reload: (itemId: number) => Promise<StockItem>;
	} = $props();

	const t = ru.stock.places;

	let cellText = $state('');
	let itemText = $state('');
	let chosen = $state.raw<StockItem | null>(null);
	let found = $state.raw<StockItem[]>([]);
	let quantity = $state(1);
	let invalidQuantity = $state(false);
	let source = $state<number | null>(null);
	let busy = $state(false);
	let cellError = $state<string | undefined>();
	let itemError = $state<string | undefined>();
	let quantityError = $state<string | undefined>();
	let problem = $state<string | undefined>();
	let searchProblem = $state<string | undefined>();

	const label = (i: StockItem) => `${i.display_name} · ${ru.stock.article(i.id)}`;
	const options = $derived(
		cellOptions(
			racks.filter(
				(r) => !r.service_point_id || !app.points.find((p) => p.id === r.service_point_id)?.archived
			),
			racks.some((r) => r.service_point_id) ? app.points : undefined
		).filter((o) => !(mode === 'move' && from && sameCell(o.ref, from)))
	);
	const target = $derived(
		mode === 'here' ? (cell?.ref ?? null) : (options.find((o) => o.value === cellText)?.ref ?? null)
	);
	// `here`: the position chosen counts while the field still shows it; edited text is a choice not made.
	const subject = $derived(
		mode === 'here' ? (chosen && itemText.trim() === label(chosen) ? chosen : null) : (item ?? null)
	);
	const targetPoint = $derived(racks.find((r) => r.id === target?.rack_id)?.service_point_id);
	const selected = $derived(mode === 'here' ? source : sourcePoint);
	const sources = $derived(subject && mode !== 'move' ? unplacedSources(subject) : []);
	const origin = $derived(sources.find((s) => (s.point ?? 0) === selected));
	const currentPlace = $derived(from && subject?.places.find((p) => sameCell(p, from)));
	const available = $derived(
		mode === 'move' ? (currentPlace?.quantity ?? 0) : (origin?.available ?? 0)
	);
	const route = $derived.by(() => {
		if (!target) return undefined;
		const start = currentPlace?.service_point_id ?? origin?.point;
		if (!start && !targetPoint) return undefined;
		const end = pointName(app.points, targetPoint);
		return (origin || from) && start !== targetPoint
			? balanceText.route(pointName(app.points, start), end)
			: balanceText.cellPoint(end);
	});
	const title = $derived(
		mode === 'put' ? t.putTitle : mode === 'move' ? t.moveTitle : t.hereTitle(cell?.code ?? '')
	);
	const submitLabel = $derived(mode === 'move' ? t.submitMove : t.submitPut);
	const itemItems = $derived(
		found.map((i) => ({ value: label(i), hint: t.itemUnplaced(i.unplaced) }))
	);

	// Every opening starts empty, with all that can be moved as the quantity.
	$effect(() => {
		if (!open) return;
		untrack(() => {
			cellText = '';
			itemText = '';
			chosen = null;
			source = null;
			found = [];
			searchProblem = undefined;
			cellError = itemError = quantityError = problem = undefined;
			invalidQuantity = false;
			quantity = Math.max(1, available);
		});
	});

	// `here`: the positions follow the typing a moment after the last key.
	$effect(() => {
		if (!open || mode !== 'here') return;
		const text = itemText.trim();
		let current = true;
		const timer = setTimeout(
			() => {
				listStock({
					query: text || undefined,
					as_text: true,
					unplaced_only: true,
					limit: 50,
					sort: 'name'
				})
					.then((page) => {
						if (!current) return;
						searchProblem = undefined;
						found = page.items.filter((i) => i.unplaced > 0);
					})
					.catch(() => {
						if (current) searchProblem = t.searchFailed;
					});
			},
			text === '' ? 0 : 250
		);
		return () => {
			current = false;
			clearTimeout(timer);
		};
	});

	function pickItem(value: string) {
		const i = found.find((f) => label(f) === value);
		if (!i) return;
		chosen = i;
		source = sources.length === 1 ? (sources[0]!.point ?? 0) : null;
		itemError = undefined;
		invalidQuantity = false;
		quantity = Math.max(1, available);
	}

	$effect(() => {
		if (open) return submitShortcut(() => void submit());
	});

	async function submit() {
		if (busy || invalidQuantity) return;
		cellError = itemError = quantityError = problem = undefined;
		if (!subject) {
			itemError = t.pickItem;
			return;
		}
		if (!target) {
			cellError = t.pickCell;
			return;
		}
		if (!available) return;
		if (quantity > available) {
			quantityError = exceedText({ unplaced: available }, currentPlace);
			invalidQuantity = false;
			quantity = available;
			return;
		}
		const requested = subject;
		busy = true;
		try {
			if (origin?.point === undefined) await onsubmit(requested, target, quantity);
			else await onsubmit(requested, target, quantity, origin.point);
			open = false;
		} catch (e) {
			await explain(e, requested);
		} finally {
			busy = false;
		}
	}

	async function explain(e: unknown, subj: StockItem) {
		const fields = e instanceof ApiError && e.code === 'validation' ? (e.body?.fields ?? []) : [];
		const conflict = isConflict(e);
		const uncertain = uncertainWrite(e);
		if (
			conflict ||
			uncertain ||
			fields.some((f) => f.field === 'quantity' && f.code === 'places_exceed')
		) {
			try {
				// При конфликте редактор карточки мог уже перечитать позицию.
				const fresh =
					conflict && item?.id === subj.id && item.version !== subj.version
						? item
						: await reload(subj.id);
				const now =
					mode === 'move' && from
						? (fresh.places.find((p) => sameCell(p, from)) ?? { ...from, quantity: 0 })
						: undefined;
				const unplaced =
					unplacedSources(fresh).find((s) => (s.point ?? 0) === selected)?.available ?? 0;
				if (mode === 'here') {
					chosen = fresh;
					itemText = label(fresh);
				}
				if (conflict) problem = balanceText.changed;
				else if (uncertain) problem = ru.scan.unknownResult;
				else quantityError = exceedText({ unplaced }, now);
				invalidQuantity = false;
				quantity = Math.max(1, Math.min(quantity, now ? now.quantity : unplaced));
			} catch (again) {
				problem = t.failed(errorMessage(again));
			}
			return;
		}
		const lost = fields.find((f) => f.code === 'no_such_place');
		if (lost) {
			cellError = lost.message || t.noSuchPlace;
			return;
		}
		problem = t.failed(errorMessage(e));
	}
</script>

<Dialog bind:open {title} dismissible={!busy}>
	<form
		class="form"
		onsubmit={(e) => {
			e.preventDefault();
			void submit();
		}}
	>
		{#if mode === 'here'}
			<Combobox
				label={t.item}
				placeholder={t.itemPlaceholder}
				items={itemItems}
				filter={false}
				error={itemError}
				disabled={busy}
				bind:value={itemText}
				onselect={pickItem}
			/>
			{#if sources.length > 1 || sources[0]?.point || (sources.length && !origin)}
				<Select
					label={balanceText.from}
					items={sources.map((s) => ({
						value: s.point ?? 0,
						label: t.line(pointName(app.points, s.point), s.available)
					}))}
					disabled={busy}
					bind:value={
						() => source,
						(value) => {
							source = value;
							invalidQuantity = false;
							quantity = Math.max(1, available);
							quantityError = undefined;
						}
					}
				/>
			{/if}
		{:else}
			<Combobox
				label={t.cell}
				placeholder={t.cellPlaceholder}
				items={options}
				allowCustom={false}
				error={cellError}
				disabled={busy}
				bind:value={cellText}
			/>
		{/if}
		<QuantityInput
			strict
			bind:invalid={invalidQuantity}
			label={t.quantity}
			disabled={!available || busy}
			hint={route}
			min={1}
			max={Math.max(1, available)}
			error={invalidQuantity ? undefined : quantityError}
			bind:value={quantity}
		/>
		{#if mode === 'here' && cellError}<p class="error" role="alert">{cellError}</p>{/if}
		{#if searchProblem}<p class="error" role="alert">{searchProblem}</p>{/if}
		{#if problem}<p class="error" role="alert">{problem}</p>{/if}
		<div class="actions">
			<Button onclick={() => (open = false)} disabled={busy}>{ru.common.cancel}</Button>
			<Button
				type="submit"
				variant="primary"
				{busy}
				disabled={invalidQuantity || (!!subject && !available)}>{submitLabel}</Button
			>
		</div>
	</form>
</Dialog>

<style>
	.form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	.error {
		margin: 0;
		color: var(--danger-text);
	}
</style>
