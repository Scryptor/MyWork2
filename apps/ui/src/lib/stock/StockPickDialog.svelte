<!-- «Добавить со склада» (decision 4): finds a position, takes a quantity and writes it off into the order.
     The stock is what the server says: when someone took the last units meanwhile, the refusal shows what is
     left and the list is brought up to date. -->
<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import { untrack } from 'svelte';
	import type { StockItem } from '$api/StockItem';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { getStockItem } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import type { OrderPartsState } from '#lib/orders/parts.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { deviceName, matchingDevices, searchDevice } from './compatibility.js';
	import { balanceRows, placeCodes, pointName } from './places.js';
	import { createStockList } from './list.svelte.js';

	let {
		open = $bindable(false),
		parts,
		brand = '',
		model = '',
		pointId
	}: {
		open: boolean;
		parts: OrderPartsState;
		brand?: string;
		model?: string;
		pointId: number | null;
	} = $props();

	const t = ru.orderParts.pick;
	const list = createStockList();
	let text = $state('');
	let scope = $state('all');
	const device = $derived(
		scope === 'device' && model.trim()
			? { model: model.trim(), brand: brand.trim() || undefined }
			: {}
	);
	const request = $derived({
		query: text.trim() || undefined,
		as_text: true,
		sort: 'name' as const,
		...device
	});
	const filters = $derived([
		{ value: 'all', label: t.all },
		{ value: 'device', label: t.device(deviceName({ brand, model })) }
	]);
	/** Списывать можно только позицию из текущей выдачи. */
	let chosenId = $state<number | null>(null);
	let checkingStock = $state(false);
	let quantity = $state(1);
	let invalidQuantity = $state(false);
	// Ноль — целенаправленное списание из группы без точки.
	let source = $state(0);
	let problem = $state<string | null>(null);
	let attempt = 0;

	const chosen = $derived(chosenId === null ? null : list.rows.find((r) => r.id === chosenId));
	const busy = $derived(parts.adding || checkingStock);
	const available = $derived(chosen ? remaining(chosen, source) : 0);
	const options = $derived(chosen ? sources(chosen) : []);
	const defaultPoint = $derived.by(() => {
		if (pointId !== null) return pointId;
		const active = app.points.filter((p) => !p.archived);
		return active.length === 1 ? active[0]!.id : 0;
	});

	function remaining(item: StockItem, id: number) {
		return balanceRows(item).find((b) => (b.service_point_id ?? 0) === id)?.quantity ?? 0;
	}

	// Точка заказа остаётся первой даже при нулевом остатке. Если деталь есть только
	// в другом филиале, мастер явно выбирает его перед списанием.
	function sources(item: StockItem) {
		const option = (id: number, n: number) => ({
			value: id,
			label: ru.stock.places.line(pointName(app.points, id), n),
			disabled: n === 0
		});
		const local = defaultPoint;
		const locations = [option(local, remaining(item, local))];
		for (const b of balanceRows(item)) {
			const id = b.service_point_id ?? 0;
			if (b.quantity > 0 && id !== local) locations.push(option(id, b.quantity));
		}
		// После отказа не теряем выбранную точку, где только что закончились запчасти.
		if (chosenId === item.id && !locations.some((p) => p.value === source)) {
			locations.push(option(source, 0));
		}
		return locations;
	}

	function selectSource(item: StockItem, id: number) {
		attempt += 1;
		source = id;
		invalidQuantity = false;
		quantity = Math.max(1, Math.min(quantity, remaining(item, id)));
		problem = null;
	}

	// Every opening starts from an empty search.
	$effect(() => {
		if (!open) {
			list.dispose();
			return;
		}
		untrack(() => {
			text = '';
			scope = 'all';
		});
	});

	// При смене режима, устройства или текста сбрасываем выбор ещё до запроса.
	$effect(() => {
		void open;
		void request;
		attempt += 1;
		chosenId = null;
		checkingStock = false;
		invalidQuantity = false;
		quantity = 1;
		problem = null;
	});

	// The list follows the search a moment after the last key; the first read is at once. Until the answer
	// comes the rows are the old ones: they cannot be chosen, so a click does not land on a row that moves.
	let loadedScope: string | null = null;
	let waiting = $state(false);
	$effect(() => {
		if (!open) {
			loadedScope = null;
			waiting = false;
			return;
		}
		const query = request;
		const mode = scope;
		waiting = true;
		const timer = setTimeout(
			() => {
				loadedScope = mode;
				waiting = false;
				list.load(query);
			},
			loadedScope !== mode ? 0 : 250
		);
		return () => clearTimeout(timer);
	});
	const refreshing = $derived(waiting || list.loading);
	const canSubmit = $derived(
		!busy &&
			!refreshing &&
			!invalidQuantity &&
			chosen &&
			chosen.quantity > 0 &&
			quantity <= available
	);

	$effect(() => {
		if (open) return submitShortcut(() => void submit());
	});

	function choose(item: StockItem) {
		chosenId = item.id;
		const hasPoint = balanceRows(item).some((b) => b.service_point_id !== null && b.quantity > 0);
		selectSource(item, hasPoint ? defaultPoint : 0);
	}

	/** Проверяем актуальный остаток, даже если позиция ушла со страницы выдачи. */
	async function refresh(id: number): Promise<StockItem | null> {
		try {
			return await getStockItem(id);
		} catch (e) {
			if (e instanceof ApiError && e.status === 404) return null;
			throw e;
		}
	}

	async function submit() {
		const item = chosen;
		if (!item || !canSubmit) return;
		const mine = ++attempt;
		problem = null;
		try {
			await parts.add(item.id, quantity, item.balances ? source : undefined);
			if (mine === attempt) open = false;
		} catch (e) {
			if (mine === attempt) await explain(e, item, mine);
		}
	}

	/** The position is gone: the list is read again without it. */
	function gone() {
		problem = t.deleted;
		chosenId = null;
		list.load(request);
	}

	async function explain(e: unknown, item: StockItem, mine: number) {
		const fields = e instanceof ApiError && e.code === 'validation' ? (e.body?.fields ?? []) : [];
		const refused = (field: string, code: string) =>
			fields.some((f) => f.field === field && f.code === code);
		if (refused('stock_item_id', 'deleted')) return gone();
		if (refused('quantity', 'not_enough_stock')) {
			checkingStock = true;
			try {
				const fresh = await refresh(item.id);
				if (mine !== attempt) return;
				if (fresh === null) return gone();
				list.update(fresh.id, (row) => (row.version <= fresh.version ? fresh : undefined));
				list.refresh();
				const left = remaining(fresh, source);
				invalidQuantity = false;
				quantity = Math.max(1, Math.min(quantity, left));
				problem = source
					? `${pointName(app.points, source)} · осталось ${ru.stock.pieces(left)}`
					: t.notEnough(left);
			} catch (again) {
				if (mine === attempt) {
					list.refresh();
					problem = t.failed(errorMessage(again));
				}
			} finally {
				if (mine === attempt) checkingStock = false;
			}
			return;
		}
		problem = t.failed(errorMessage(e));
	}
</script>

<Dialog bind:open title={t.title} dismissible={!parts.adding}>
	<div class="pick">
		{#if model.trim()}
			<div class="scope">
				<SegmentedControl label={t.scope} options={filters} bind:value={scope} disabled={busy} />
			</div>
		{/if}
		<TextInput
			type="search"
			ariaLabel={t.search}
			placeholder={t.searchPlaceholder}
			autocomplete="off"
			disabled={busy}
			bind:value={text}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>

		{#if list.error && list.rows.length === 0}
			<p class="error" role="alert">{t.loadFailed}</p>
			<div>
				<Button size="sm" onclick={() => list.load(request)}>{ru.common.retry}</Button>
			</div>
		{:else if list.rows.length === 0}
			{#if refreshing}
				<div class="wait"><Spinner /></div>
			{:else}
				<p class="muted">{t.none}. {t.noneHint}</p>
			{/if}
		{:else}
			<ul class="rows" aria-label={t.list} aria-busy={refreshing}>
				{#each list.rows as item (item.id)}
					{@const match =
						scope === 'device' ? matchingDevices(item, brand, model) : searchDevice(item, text)}
					<li>
						<button
							type="button"
							class="row"
							aria-pressed={chosenId === item.id}
							disabled={item.quantity === 0 || busy || refreshing}
							onclick={() => choose(item)}
						>
							<span class="name">{item.display_name}</span>
							<span class="num">{ru.stock.pieces(item.quantity)}</span>
							<span class="num price">{formatMoney(item.price)}</span>

							{#if match}<span class="places match">{match}</span>{/if}
							{#if item.quantity === 0}<span class="muted">{t.outOfStock}</span>{/if}
							{#if item.quantity > 0}
								{#each sources(item) as location (location.value)}
									{@const cells = item.places.filter(
										(p) => (p.service_point_id ?? 0) === location.value
									)}
									<span class="muted places"
										>{location.label}{#if cells.length}
											· {placeCodes(cells)}{/if}</span
									>
								{/each}
							{/if}
						</button>
					</li>
				{/each}
			</ul>
			{#if list.error}
				<p class="error" role="alert">{t.loadFailed}</p>
				<div>
					<Button size="sm" onclick={() => list.loadMore()}>{ru.common.retry}</Button>
				</div>
			{:else if list.rows.length < list.total}
				<div>
					<Button size="sm" busy={list.loading} onclick={() => list.loadMore()}>{t.more}</Button>
				</div>
			{/if}
		{/if}

		{#if chosen && chosen.quantity > 0}
			{@const item = chosen}
			{#if options.length > 1}
				<Select
					label="Откуда списать"
					items={options}
					disabled={busy}
					bind:value={() => source, (id) => id !== null && selectSource(item, id)}
					hint={available === 0 ? 'Выберите точку с остатком' : undefined}
				/>
			{/if}
			{#if available > 0}
				<QuantityInput
					strict
					bind:invalid={invalidQuantity}
					label={t.quantity}
					min={1}
					max={available}
					disabled={busy}
					bind:value={quantity}
				/>
			{/if}
		{/if}
		{#if problem}<p class="error" role="alert">{problem}</p>{/if}
	</div>
	{#snippet footer()}
		<Button disabled={parts.adding} onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button variant="primary" {busy} disabled={!canSubmit} onclick={() => void submit()}
			>{t.submit}</Button
		>
	{/snippet}
</Dialog>

<style>
	.pick {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.rows {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		max-height: 40vh;
		margin: 0;
		padding: 0;
		overflow-y: auto;
		list-style: none;
	}
	.rows[aria-busy='true'] {
		opacity: 0.6;
		pointer-events: none;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-1) var(--space-3);
		width: 100%;
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		text-align: start;
		cursor: pointer;
	}
	.row:hover:not(:disabled) {
		background: var(--surface-2);
	}
	.row[aria-pressed='true'] {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.row:focus-visible {
		outline: 2px solid var(--focus);
	}
	.row:disabled {
		color: var(--text-disabled);
		cursor: not-allowed;
	}
	.name {
		flex: 1 1 12rem;
		min-width: 0;
		overflow-wrap: anywhere;
		font-weight: 500;
	}
	.price {
		margin-inline-start: auto;
	}
	.scope :global(label) {
		max-width: 100%;
		min-width: 0;
		height: auto;
		min-height: var(--control-sm);
		white-space: normal;
		overflow-wrap: anywhere;
		box-sizing: border-box;
	}
	.match {
		color: var(--accent-text);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	.places {
		flex-basis: 100%;
	}
	.muted {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.error {
		margin: 0;
		color: var(--danger-text);
	}
	.wait {
		display: flex;
		justify-content: center;
		padding: var(--space-4);
	}
</style>
