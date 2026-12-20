<script lang="ts">
	import Camera from '@lucide/svelte/icons/camera';
	import CameraOff from '@lucide/svelte/icons/camera-off';
	import { onDestroy } from 'svelte';
	import type { StockItem } from '$api/StockItem';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { getStockItem, listStockRacks, moveStock, putStock } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import type { ScanResult } from '#lib/design/scanner.js';
	import { ru } from '#lib/i18n/ru.js';
	import { balanceText } from '#lib/stock/balance-text.js';
	import { cellOf, pointName, sameCell, type CellOption } from '#lib/stock/places.js';
	import Button from '#lib/ui/Button.svelte';
	import { canStreamVideo } from '#lib/ui/camera.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { readCamera } from './camera.js';
	import { articleId, destination, moveSources, orderCode } from './codes.js';

	let {
		open = $bindable(false),
		canViewStock,
		canEditStock,
		onorder,
		onitem,
		onmoved
	}: {
		open: boolean;
		canViewStock: boolean;
		canEditStock: boolean;
		onorder: (scan: ScanResult) => void;
		onitem: (id: number) => void;
		onmoved: (message: string) => void;
	} = $props();

	const t = ru.scan;
	type Mode = 'order' | 'product' | 'move';
	const modes = $derived.by(() => {
		const options: { value: Mode; label: string }[] = [{ value: 'order', label: t.order }];
		if (canViewStock) options.push({ value: 'product', label: t.product });
		if (canViewStock && canEditStock) options.push({ value: 'move', label: t.move });
		return options;
	});
	let mode = $state<Mode>('order');
	let busy = $state(false);
	let text = $state('');
	let problem = $state('');
	let video = $state<HTMLVideoElement>();
	const live = canStreamVideo();
	let camera = $state(live);
	let unavailable = $state(live ? '' : t.noCamera);
	let target = $state.raw<CellOption | null>(null);
	let item = $state.raw<StockItem | null>(null);
	let selected = $state<number | null>(null);
	let quantity = $state(1);
	let invalidQuantity = $state(false);
	const cellStep = $derived(mode === 'move' && !target);
	const label = $derived(cellStep ? t.cellInput : mode === 'order' ? t.orderInput : t.itemInput);
	const hint = $derived(cellStep ? t.cellHint : mode === 'order' ? t.orderHint : t.itemHint);
	const sources = $derived(item && target ? moveSources(item, target.ref) : []);
	const source = $derived(selected === null ? undefined : sources[selected]);

	let disposed = false;
	onDestroy(() => {
		disposed = true;
	});

	$effect(() => {
		if (!open || !camera || !video || busy || item) return;
		// Пока сотрудник переводит телефон на товар, в кадре остаётся этикетка ячейки.
		return readCamera(
			video,
			(code) => void accept(code, true),
			(message) => {
				camera = false;
				unavailable = message;
			},
			undefined,
			target?.value
		);
	});

	$effect(() => {
		if (open)
			return submitShortcut(() => {
				if (item) void confirmMove();
				else void accept(text);
			});
	});

	function startCamera() {
		text = problem = unavailable = '';
		camera = true;
	}

	function showItem(next: StockItem | null) {
		item = next;
		selected = sources.length === 1 ? 0 : null;
		invalidQuantity = false;
		quantity = 1;
		text = '';
	}

	function restart(next: Mode, keepCell = false) {
		if (busy) return;
		mode = next;
		if (!keepCell) target = null;
		showItem(null);
		problem = '';
	}

	async function accept(input: string, scanned = false) {
		const code = input.trim();
		if (busy || item || !code) return;
		camera = false;
		problem = '';
		text = code;
		if (mode === 'order') {
			open = false;
			onorder(orderCode(code));
			return;
		}
		if (!canViewStock || (mode === 'move' && !canEditStock)) return;
		busy = true;
		try {
			if (cellStep) {
				target = destination(await listStockRacks({}), code);
				if (!target) problem = t.invalidCell;
				else if (target.pointId && app.points.some((p) => p.id === target?.pointId && p.archived)) {
					target = null;
					problem = balanceText.archivedCell;
				} else {
					text = '';
					camera = scanned;
				}
				return;
			}
			const id = articleId(code);
			if (!id) {
				problem = t.invalidItem;
				return;
			}
			const found = await getStockItem(id);
			if (disposed || !open) return;
			if (mode === 'product') {
				open = false;
				onitem(found.id);
			} else showItem(found);
		} catch (e) {
			problem =
				e instanceof ApiError && e.status === 404 && !cellStep
					? t.itemNotFound(Number(code))
					: errorReason(e);
		} finally {
			busy = false;
		}
	}

	/** Сверяем адреса и доступный остаток перед записью. После отказа не повторяем команду. */
	async function reload(previous: StockItem, cell: CellOption) {
		const [fresh, racks] = await Promise.all([getStockItem(previous.id), listStockRacks({})]);
		const current = destination(racks, cell.value);
		if (!current || !sameCell(current.ref, cell.ref) || current.pointId !== cell.pointId) {
			target = null;
			showItem(null);
			problem = t.cellChanged;
			return false;
		}
		if (
			fresh.version !== previous.version ||
			fresh.display_name !== previous.display_name ||
			fresh.unplaced !== previous.unplaced ||
			JSON.stringify(fresh.balances) !== JSON.stringify(previous.balances) ||
			JSON.stringify(fresh.places) !== JSON.stringify(previous.places)
		) {
			showItem(fresh);
			problem = t.stockChanged;
			return false;
		}
		return true;
	}

	async function confirmMove() {
		if (
			busy ||
			!canViewStock ||
			!canEditStock ||
			!source ||
			!target ||
			!item ||
			invalidQuantity ||
			quantity < 1 ||
			quantity > source.available
		)
			return;
		const previous = item;
		const cell = target;
		const { from, point } = source;
		problem = '';
		busy = true;
		try {
			if (!(await reload(previous, cell)) || disposed || !open) return;
			try {
				const result = from
					? await moveStock(previous.id, {
							version: previous.version,
							from: cellOf(from),
							to: cell.ref,
							quantity
						})
					: await putStock(previous.id, {
							version: previous.version,
							place: cell.ref,
							quantity,
							service_point_id: point
						});
				const placed = result.places.find((p) => sameCell(p, cell.ref));
				if (!placed) {
					showItem(result);
					problem = t.unknownResult;
					return;
				}
				open = false;
				onmoved(t.moved(placed.code, quantity));
			} catch (e) {
				if (e instanceof ApiError && e.code === 'network') {
					showItem(null);
					problem = t.unknownResult;
				} else if (await reload(previous, cell)) problem = errorReason(e);
			}
		} catch (e) {
			problem = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:document
	onvisibilitychange={() => {
		if (document.hidden) camera = false;
	}}
/>

<Dialog bind:open title={t.title} dismissible={!busy}>
	<div class="workflow">
		{#if modes.length > 1}
			<SegmentedControl
				label={t.mode}
				options={modes}
				bind:value={() => mode, (next) => restart(next)}
				disabled={busy}
			/>
		{/if}
		{#if target}
			<div class="destination">
				<strong class="num"
					>{t.to(target.value)}{#if target.pointId}
						· {pointName(app.points, target.pointId)}{/if}</strong
				>
				<Button variant="ghost" disabled={busy} onclick={() => restart('move')}
					>{t.changeCell}</Button
				>
			</div>
		{/if}
		{#if item}
			<div>
				<strong>{item.display_name}</strong>
				<div class="secondary">{ru.stock.article(item.id)}</div>
			</div>
			{#if sources.length}
				<Select
					label={t.from}
					disabled={busy}
					items={sources.map(({ from, point, available }, i) => ({
						value: i,
						label: ru.stock.places.line(
							from?.service_point_id || point !== undefined
								? `${pointName(app.points, from?.service_point_id ?? point)} · ${from?.code ?? t.unplaced}`
								: (from?.code ?? t.unplaced),
							available
						)
					}))}
					bind:value={
						() => selected,
						(v) => {
							selected = v;
							invalidQuantity = false;
							quantity = 1;
						}
					}
				/>
				<QuantityInput
					strict
					bind:invalid={invalidQuantity}
					label={ru.stock.places.quantity}
					disabled={busy || !source}
					min={1}
					max={source?.available ?? 1}
					bind:value={quantity}
				/>
			{:else}
				<p role="status">{item.quantity === 0 ? ru.stock.places.nothing : t.allHere}</p>
			{/if}
		{:else}
			{#if camera}
				<p role="status">{hint}</p>
				<div class="preview">
					<video bind:this={video} autoplay muted playsinline aria-label={hint}></video>
				</div>
			{:else if unavailable}
				<p role="status" class="secondary">{unavailable}</p>
			{/if}
			{#if live}
				<Button
					icon={camera ? CameraOff : Camera}
					disabled={busy}
					onclick={() => {
						if (camera) camera = false;
						else startCamera();
					}}
				>
					{camera ? t.stop : t.start}
				</Button>
			{/if}
			<TextInput
				{label}
				bind:value={text}
				autocomplete="off"
				disabled={busy}
				inputmode={mode === 'order' || cellStep ? 'text' : 'numeric'}
				placeholder={cellStep ? ru.stock.places.cellPlaceholder : undefined}
				oninput={() => {
					camera = false;
					problem = '';
				}}
				onenter={() => void accept(text)}
			/>
		{/if}
		{#if problem}<p class="problem" role="alert">{problem}</p>{/if}
	</div>
	{#snippet footer()}
		{#if item}
			<Button disabled={busy} onclick={() => restart('move', true)}>{t.changeItem}</Button>
			{#if sources.length}
				<Button
					variant="primary"
					{busy}
					disabled={!source || invalidQuantity}
					onclick={() => void confirmMove()}>{t.move}</Button
				>
			{/if}
		{:else}
			<Button variant="primary" {busy} disabled={!text.trim()} onclick={() => void accept(text)}>
				{mode === 'move' ? t.next : t.find}
			</Button>
		{/if}
	{/snippet}
</Dialog>

<style>
	.workflow {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.destination {
		display: flex;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		gap: var(--space-1);
		padding: var(--space-2);
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}
	.preview {
		position: relative;
		background: var(--surface-2);
		border-radius: var(--radius-md);
		overflow: hidden;
	}
	video {
		display: block;
		width: 100%;
		aspect-ratio: 16 / 9;
		object-fit: cover;
	}
	.preview::after {
		content: '';
		position: absolute;
		inset: 50% var(--space-3) auto;
		border-top: 2px solid var(--accent);
	}
	p {
		margin: 0;
	}
	.secondary {
		color: var(--text-2);
	}
	.problem {
		color: var(--danger-text);
	}
</style>
