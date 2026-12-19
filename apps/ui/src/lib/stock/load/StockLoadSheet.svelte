<script lang="ts">
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import FileInput from '@lucide/svelte/icons/file-input';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import type { StockCategory } from '$api/StockCategory';
	import { errorReason } from '#lib/api/client.js';
	import { stockSuppliers } from '#lib/api/stock-catalog.js';
	import { app } from '#lib/app/context.svelte.js';
	import { onSessionReset } from '#lib/app/session-reset.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import LoadSource from './LoadSource.svelte';
	import LoadReview from './LoadReview.svelte';
	import { createLoadSource } from './source.svelte.js';
	import { createLoadReview, type CheckedLoad } from './review.svelte.js';

	let {
		categories = [],
		categoryId = null,
		preferredPoint,
		onclose,
		onshowdeleted,
		onconfirm
	}: {
		categories?: StockCategory[];
		categoryId?: number | null;
		preferredPoint?: number | null;
		onclose: () => void;
		onshowdeleted?: (id: number) => void;
		onconfirm: (checked: CheckedLoad) => void | Promise<void>;
	} = $props();

	const t = ru.stock.load;
	const review = createLoadReview();
	const source = untrack(() =>
		createLoadSource({ preferredPoint, categoryId }, review.reset, review.updateOptions)
	);
	const author = untrack(() => app.me.user_id);
	const permissions = untrack(() =>
		(['stock_view', 'stock_create', 'stock_edit', 'stock_delete'] as const).filter((p) =>
			app.can(p)
		)
	);
	let closed = $state(false);
	const allowed = $derived(
		!closed &&
			app.stockCatalogSupported &&
			app.me.user_id === author &&
			permissions.every((p) => app.can(p)) &&
			app.can('stock_view') &&
			(app.can('stock_create') || app.can('stock_edit'))
	);
	let second = $state(false);
	let dismiss = $state(false);
	let sending = $state(false);
	let handoffError = $state('');
	let suppliers = $state.raw<string[]>([]);
	let supplierError = $state(false);
	let loading: AbortController | undefined;
	let body = $state<HTMLDivElement>();
	let heading = $state<HTMLElement>();
	const summary = $derived(review.summary);
	const error = $derived(review.error || handoffError);

	async function loadSuppliers() {
		loading?.abort();
		const signal = (loading = new AbortController()).signal;
		try {
			const reply = await stockSuppliers(signal);
			if (!signal.aborted) {
				suppliers = reply;
				supplierError = false;
			}
		} catch {
			if (!signal.aborted) supplierError = true;
		}
	}

	function dispose() {
		loading?.abort();
		source.dispose();
		suppliers = [];
		dismiss = false;
	}
	function close() {
		if (closed) return;
		closed = true;
		dispose();
		onclose();
	}
	$effect(() => {
		if (!closed && !allowed) untrack(close);
	});
	onMount(() => {
		if (allowed) void loadSuppliers();
		return onSessionReset(close);
	});
	onDestroy(dispose);

	async function showStep(next: boolean) {
		review.cancel();
		second = next;
		handoffError = '';
		await tick();
		if (body?.parentElement) body.parentElement.scrollTop = 0;
		heading?.focus();
	}
	function requestClose() {
		if (sending || dismiss) return;
		if (display.phone && second) {
			void showStep(false);
			return;
		}
		if (source.dirty) dismiss = true;
		else close();
	}
	async function focusProblem() {
		await tick();
		const node =
			body?.querySelector<HTMLElement>('[aria-invalid="true"]') ??
			(source.missingName
				? body?.querySelector<HTMLElement>('[data-columns] [role="combobox"]')
				: null) ??
			body?.querySelector<HTMLElement>('[role="alert"]');
		if (node) {
			if (node.getAttribute('role') === 'alert') node.tabIndex = -1;
			node.focus();
		}
	}

	async function check() {
		if (!allowed || review.pending || sending) return;
		handoffError = '';
		if (!second && !(await source.prepare())) {
			await focusProblem();
			return;
		}
		if (!allowed || review.pending) return;
		const ok = review.input
			? await review.check()
			: await review.check(source.input(), source.table!.empty_rows);
		if (!allowed) return;
		if (ok && !second) await showStep(true);
		else if (!ok && review.error) await focusProblem();
	}
	async function confirm() {
		if (!allowed || !second || sending || source.missingPoint) return;
		const selection = review.selection();
		if (!selection) return;
		sending = true;
		handoffError = '';
		try {
			await onconfirm(selection);
		} catch (e) {
			handoffError = errorReason(e);
			await focusProblem();
		} finally {
			sending = false;
		}
	}
</script>

{#if allowed}
	<Sheet
		title={t.title}
		bind:open={
			() => allowed,
			(v) => {
				if (!v) requestClose();
			}
		}
	>
		{#snippet header()}
			<div class="step">
				{#if !display.phone}<FileInput size={20} aria-hidden="true" />{/if}
				<h3 bind:this={heading} tabindex="-1">{second ? t.review : t.source}</h3>
				<span class="num">{display.phone ? '' : 'Шаг '}{second ? 2 : 1} из 2</span>
				{#if !display.narrow}<div class="progress">
						<ProgressBar label={t.title} value={second ? 2 : 1} max={2} />
					</div>{/if}
			</div>
		{/snippet}
		<div class="stock-load" bind:this={body} inert={sending}>
			{#if error}
				<Callout tone="danger"
					><div class="stock-load-note">
						<TriangleAlert size={16} aria-hidden="true" />{error}
					</div></Callout
				>
			{/if}
			{#if second}
				{#if source.missingPoint}
					<Callout tone="danger"
						><div class="stock-load-note">
							<TriangleAlert size={16} aria-hidden="true" />Точка недоступна. Вернитесь к источнику
							и выберите действующую точку.
						</div></Callout
					>
				{/if}
				<LoadReview {review} {source} {categories} {onshowdeleted} />
			{:else}
				<LoadSource
					{source}
					{categories}
					{suppliers}
					{supplierError}
					retrySuppliers={loadSuppliers}
				/>
			{/if}
		</div>
		{#snippet footer()}
			<div class="stock-load-foot">
				<div class="totals num" aria-live="polite">
					{#if second}
						{#if source.catalog}
							<div>
								<strong>Справочник</strong>
								<span
									>{countLabel(summary.insert_offers, ['новое', 'новых', 'новых'])} · {countLabel(
										summary.update_offers,
										['обновление', 'обновления', 'обновлений']
									)}</span
								>
							</div>
						{/if}
						{#if source.stock}
							<div>
								<strong>Склад</strong>
								<span
									>{countLabel(summary.create_items, [
										'новая позиция',
										'новые позиции',
										'новых позиций'
									])} · {countLabel(summary.link_existing, ['связь', 'связи', 'связей'])}</span
								>
							</div>
						{/if}
					{:else if source.table?.rows.length}
						<span class="stock-load-note">
							{#if !source.missingName}<CircleCheck size={16} aria-hidden="true" />{/if}
							{source.missingName ? 'Выберите наименование' : 'Выбрано наименование'} · {countLabel(
								source.count,
								t.rows
							)}
						</span>
					{/if}
				</div>
				<div class="buttons">
					{#if !display.phone}
						<Button disabled={sending} onclick={() => (second ? showStep(false) : requestClose())}
							>{second ? ru.common.back : ru.common.cancel}</Button
						>
					{/if}
					{#if !second || review.needsCheck}
						<Button
							variant="primary"
							busy={review.pending || source.reading}
							disabled={sending || !source.ready || source.missingPoint}
							onclick={check}>{second ? t.recheck : t.check}</Button
						>
					{:else}
						<Button
							variant="primary"
							disabled={!summary.selected || source.missingPoint}
							busy={sending}
							onclick={confirm}
						>
							Импортировать {countLabel(summary.selected, t.selected)}
						</Button>
					{/if}
				</div>
			</div>
		{/snippet}
	</Sheet>
	<ConfirmDialog
		bind:open={dismiss}
		title={t.discardTitle}
		description={t.discard}
		confirmLabel={ru.stock.entry.close}
		onconfirm={close}
	/>
{/if}

<style>
	:global(.mw-dialog-head):has(.step) {
		flex-direction: row;
		gap: var(--space-3);
		align-items: center;
		flex-wrap: wrap;
		border-bottom: 1px solid var(--border);
	}
	.step {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex: 1 1 auto;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.step :global(svg) {
		color: var(--accent);
		order: -1;
	}
	.step h3 {
		margin: 0;
		font-size: inherit;
		font-weight: 500;
	}
	.step .num {
		margin-left: auto;
		white-space: nowrap;
	}
	.progress {
		width: 6rem;
	}
	.stock-load {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
		padding-block: var(--space-2);
	}
	.stock-load-foot,
	.buttons,
	.totals > div {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-3);
	}
	.stock-load-foot {
		width: 100%;
		justify-content: space-between;
		overflow-wrap: anywhere;
		row-gap: var(--space-2);
	}
	.totals {
		display: grid;
		gap: var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.totals strong {
		color: var(--text);
	}
	.buttons {
		margin-left: auto;
		gap: var(--space-2);
	}
	:global(.stock-load-section) {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	:global(.stock-load-section h4),
	:global(.stock-load-note) {
		display: flex;
		gap: var(--space-2);
		align-items: flex-start;
		margin: 0;
	}
	:global(.stock-load-section h4 svg),
	:global(.stock-load-note svg) {
		flex: none;
		margin-top: var(--space-0-5);
	}
	:global(.stock-load-section h4 svg) {
		color: var(--accent-text);
	}
	:global(.stock-load-line) {
		display: flex;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	:global(.stock-load-muted) {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	:global(.stock-load :is(.btn, .row)),
	.buttons :global(.btn) {
		min-height: var(--control-md);
		height: auto;
		white-space: normal;
		max-width: 100%;
		overflow-wrap: anywhere;
		align-items: center;
	}
	:global(.stock-load .btn),
	.buttons :global(.btn) {
		padding-block: var(--space-1);
	}
	:global(.stock-load .btn.ghost) {
		color: var(--accent-text);
	}
	:global(.stock-load .row .box) {
		margin-top: 0;
	}
	:global([data-width='xs'] .stock-load :is(.row, .btn, .mw-box)),
	:global([data-width='xs']) .buttons :global(.btn),
	:global([data-width='xs'] .mw-sheet:has(.stock-load) .mw-dialog-close) {
		min-height: var(--touch-target);
		min-width: var(--touch-target);
	}
	:global([data-width='xs']) .step {
		flex-basis: 100%;
	}
	:global([data-width='xs'] .mw-dialog-head):has(.step) {
		gap: var(--space-1);
	}
	:global([data-width='xs']) .buttons,
	:global([data-width='xs']) .buttons :global(.btn) {
		width: 100%;
	}
	:global([data-width='xs']) .totals:empty {
		display: none;
	}
	:global([data-width='xs']) .totals > div {
		column-gap: var(--space-2);
	}
	:global([data-width='xs'] .mw-dialog-foot):has(.stock-load-foot) {
		padding-block: var(--space-2);
		max-height: 42dvh;
		overflow-y: auto;
	}
</style>
