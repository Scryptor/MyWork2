<!-- Запчасть клиента меняется вместе с заказом. У списаний своя очередь и право на просмотр склада. -->
<script lang="ts">
	import Package from '@lucide/svelte/icons/package';
	import Plus from '@lucide/svelte/icons/plus';
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import type { OrderPart } from '$api/OrderPart';
	import type { ClientPartInfo } from '$api/ClientPartInfo';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatRelative } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { pointName } from '#lib/stock/places.js';
	import { stockItemHref } from '#lib/stock/view.js';
	import StockPickDialog from '#lib/stock/StockPickDialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import FieldDispute from '#lib/ui/FieldDispute.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { OrderPartsState } from './parts.svelte.js';
	import type { OrderEditor } from './editor.svelte.js';

	let {
		parts,
		editor,
		clientParts = [],
		pointId = null,
		brand = '',
		model = '',
		panel = false,
		onreviewed
	}: {
		parts: OrderPartsState;
		editor: OrderEditor;
		clientParts?: string[];
		pointId?: number | null;
		brand?: string;
		model?: string;
		panel?: boolean;
		onreviewed?: () => void;
	} = $props();

	let prompt = $state<HTMLElement | null>(null);
	onMount(() => {
		if (!onreviewed) return;
		void parts.load();
		prompt?.scrollIntoView?.({ block: 'nearest' });
	});

	const t = ru.orderParts;
	const canView = $derived(app.can('stock_view'));
	const canEdit = $derived(app.can('orders_edit') && !editor.order.deleted_at);
	const canWrite = $derived(canEdit && canView);
	const clientPart = $derived(
		editor.autosave.value('client_part_info', editor.order.client_part_info)
	);
	const dispute = $derived(editor.conflicts.get('client_part_info'));
	const stages = [
		{ value: 'none', label: t.noClientPart },
		{ value: 'ordered', label: t.clientOrdered },
		{ value: 'received', label: t.clientDelivered }
	];
	const stage = $derived(!clientPart ? 'none' : clientPart.pending ? 'ordered' : 'received');
	const names = $derived([
		{ value: '', label: ru.order.unspecifiedPart },
		...Array.from(
			new Set([...clientParts, clientPart?.name].filter((v): v is string => !!v)),
			(value) => ({ value, label: value })
		)
	]);
	function changeStage(value: string) {
		editor.autosave.commit(
			'client_part_info',
			value === 'none' ? null : { name: clientPart?.name ?? '', pending: value === 'ordered' }
		);
	}
	function namePart(value: string | null) {
		if (clientPart)
			editor.autosave.commit('client_part_info', { ...clientPart, name: value ?? '' });
	}
	function describe(info: ClientPartInfo | null) {
		if (!info) return t.noClientPart;
		return [info.pending ? t.clientOrdered : ru.order.fromClient, info.name]
			.filter(Boolean)
			.join(' · ');
	}
	const count = $derived(parts.parts.length);
	let expanded = $state(false);
	$effect(() => {
		if (parts.error || count || clientPart || dispute) expanded = true;
	});
	const summary = $derived.by(() => {
		const stock = parts.error
			? t.loadFailed
			: count
				? formatMoney(parts.total)
				: parts.loading
					? ru.common.loading
					: '';
		return clientPart
			? [describe(clientPart), stock].filter(Boolean).join(' · ')
			: stock || t.empty;
	});

	let picking = $state(false);
	export function addPart() {
		if (canWrite) picking = true;
	}
	let giving = $state<OrderPart | null>(null);

	/** The line of a row: «имя × n — сумма». */
	const meta = (p: OrderPart) =>
		p.legacy ? t.legacy : t.by(p.added_by_name, formatRelative(p.added_at, serverClock.now()));

	function returnText(p: OrderPart) {
		if (!p.item_exists) return t.giveBackNoItem(p.name, p.quantity);
		if (p.service_point_id == null) return t.giveBackText(p.name, p.quantity);
		return `Вернуть «${p.name}» × ${p.quantity} на точку «${pointName(app.points, p.service_point_id)}» без ячейки?`;
	}

	async function giveBack(p: OrderPart) {
		try {
			await parts.giveBack(p.id);
		} catch (e) {
			toast.show({ message: t.giveBackFailed(errorReason(e)), tone: 'danger' });
		}
	}
</script>

{#snippet addButton()}
	{#if canWrite}
		<Button size="sm" icon={Plus} onclick={addPart}>{t.add}</Button>
	{/if}
{/snippet}

{#snippet list()}
	{#if canEdit && editor.order.client_part_info !== undefined}
		<div class="client-part">
			<span class="meta">{ru.order.clientPart}</span>
			<SegmentedControl
				size="sm"
				label={ru.order.clientPart}
				options={stages}
				bind:value={() => stage, changeStage}
			/>
			{#if clientPart}
				<Select
					ariaLabel={ru.order.clientPart}
					items={names}
					bind:value={() => clientPart?.name ?? '', namePart}
				/>
			{/if}
			{#if dispute}
				<FieldDispute
					label={ru.order.clientPart}
					theirs={describe(dispute.theirs as ClientPartInfo | null)}
					onkeep={() => editor.keep('client_part_info')}
					ontake={() => editor.take('client_part_info')}
				/>
			{/if}
		</div>
	{:else if clientPart}
		<p class="text">{describe(clientPart)}</p>
	{/if}
	{#if parts.error}
		<p class="error" role="alert">{t.loadFailed}: {parts.error}</p>
		<div>
			<Button size="sm" busy={parts.loading} onclick={() => void parts.load()}
				>{ru.common.retry}</Button
			>
		</div>
	{:else if parts.parts.length > 0}
		<ul>
			{#each parts.parts as p (p.id)}
				<li>
					<div class="line">
						<span class="text">
							{#if canView && p.item_exists && p.stock_item_id !== null}
								<a href={resolve(stockItemHref(p.stock_item_id))}>{p.name}</a>
							{:else}
								{p.name}
							{/if}
							× {p.quantity} — <span class="num">{formatMoney(p.sum)}</span>
						</span>
						{#if canWrite}
							<Button
								size="sm"
								variant="ghost"
								icon={Undo2}
								aria-label="{t.giveBack}: {p.name}"
								busy={parts.isReturning(p.id)}
								onclick={() => (giving = p)}>{t.giveBack}</Button
							>
						{/if}
					</div>
					<p class="meta">
						{meta(p)}{#if !p.item_exists}<span class="num"> · {t.noItem}</span>{/if}
					</p>
					{#if canView && (p.service_point_id != null || p.places.length > 0)}
						<p class="meta">
							{#if p.service_point_id != null}{pointName(app.points, p.service_point_id)}{/if}
							{#if p.service_point_id != null && p.places.length > 0}
								·
							{/if}
							{p.places.join(', ')}
						</p>
					{/if}
				</li>
			{/each}
		</ul>
		<p class="total num">{t.total} <strong>{formatMoney(parts.total)}</strong></p>
	{:else if !parts.loading && !panel && !clientPart}
		<p class="meta">{t.empty}</p>
	{/if}
{/snippet}

{#if panel}
	<Disclosure title={t.title} icon={Package} meta={summary} bind:expanded>
		{#if canWrite}<div>{@render addButton()}</div>{/if}
		{@render list()}
	</Disclosure>
{:else}
	<div class:review={!!onreviewed} bind:this={prompt}>
		<Section title={onreviewed ? t.check : t.title} icon={Package} region actions={addButton}>
			{@render list()}
			{#if onreviewed}
				<div><Button size="sm" variant="ghost" onclick={onreviewed}>{ru.common.close}</Button></div>
			{/if}
		</Section>
	</div>
{/if}

{#if canWrite}
	<StockPickDialog bind:open={picking} {parts} {pointId} {brand} {model} />
{/if}
<ConfirmDialog
	bind:open={() => giving !== null, (v) => !v && (giving = null)}
	title={t.giveBackTitle}
	description={giving === null ? '' : returnText(giving)}
	confirmLabel={t.giveBackConfirm}
	tone="primary"
	onconfirm={() => (giving ? giveBack(giving) : undefined)}
/>

<style>
	.client-part {
		display: flex;
		flex-direction: column;
		gap: var(--space-1-5);
		min-width: 0;
	}
	.client-part > .meta {
		font-weight: 500;
		color: var(--text-2);
	}
	.client-part :global([role='radiogroup']) {
		flex-wrap: nowrap;
	}
	.client-part :global([role='radiogroup'] label) {
		flex: 1 1 auto;
		justify-content: center;
		height: auto;
		min-height: var(--control-sm);
		text-align: center;
		white-space: normal;
		text-wrap: balance;
	}
	.review {
		padding: var(--space-3);
		border-radius: var(--radius-md);
		background: var(--accent-soft);
	}

	ul {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		overflow-wrap: anywhere;
	}
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.text {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	p {
		margin: 0;
	}
	.meta {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.total {
		text-align: end;
	}
	.error {
		color: var(--danger-text);
	}
</style>
