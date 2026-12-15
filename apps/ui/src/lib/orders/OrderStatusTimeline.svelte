<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import Pencil from '@lucide/svelte/icons/pencil';
	import X from '@lucide/svelte/icons/x';
	import { tick } from 'svelte';
	import type { Order } from '$api/Order';
	import { errorReason } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { matchShortcut } from '#lib/design/hotkeys.svelte.js';
	import { statusHue } from '#lib/design/status-colors.js';
	import {
		formatDay,
		formatTime,
		localDateTimeValue,
		parseLocalDateTime
	} from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import OrderDateTime from '#lib/ui/OrderDateTime.svelte';
	import type { OrderEditor } from './editor.svelte.js';
	import type { StatusItem } from './history.js';
	import { saveOrderDates } from './order-dates.js';

	let {
		items,
		editor,
		preview = Infinity,
		editable = false
	}: {
		items: StatusItem[];
		preview?: number;
		editor: OrderEditor;
		editable?: boolean;
	} = $props();

	const t = ru.order.dates;
	const key = (item: StatusItem) => (item.kind === 'receipt' ? 'receipt' : item.id);
	const name = (item: StatusItem) => (item.kind === 'receipt' ? ru.orders.received : item.text);
	function hue(item: StatusItem) {
		if (item.kind === 'receipt') return 'blue';
		const status = item.statusId && app.statusById(item.statusId);
		return status ? statusHue(status.color) : 'gray';
	}

	let active = $state.raw<{ item: StatusItem; base: Order; trigger: HTMLElement } | null>(null);
	let form = $state<HTMLDivElement>();
	let value = $state('');
	let invalid = $state(false);
	let busy = $state(false);
	let error = $state('');
	let stale = $state<ReturnType<typeof key> | null>(null);
	let expanded = $state(false);
	// Новая запись с другой кассы может вытеснить открытую строку за пределы первых трёх.
	const pinned = $derived(active ? key(active.item) : stale);
	const displaced = $derived(
		pinned !== null && items.findIndex((item) => key(item) === pinned) >= preview
	);
	const showAll = $derived(expanded || displaced);
	const visible = $derived(showAll ? items : items.slice(0, preview));

	$effect(() => {
		const edit = active;
		if (edit && (!editable || !items.some((row) => key(row) === key(edit.item)))) active = null;
	});

	async function begin(item: StatusItem, trigger: HTMLElement) {
		const time = parseLocalDateTime(item.at);
		if (!editable || !time || busy || item.kind === 'warranty') return;
		stale = null;
		error = '';
		invalid = false;
		value = localDateTimeValue(time);
		active = { item, base: editor.order, trigger };
		await tick();
		form?.querySelector('input')?.focus();
	}

	async function close() {
		const trigger = active?.trigger;
		active = null;
		await tick();
		trigger?.focus({ preventScroll: true });
	}

	async function save() {
		if (!editable || !active || invalid || busy) return;
		const { item, base } = active;
		const original = parseLocalDateTime(item.at);
		if (!original || value === localDateTimeValue(original)) return close();
		busy = true;
		error = '';
		try {
			await saveOrderDates(
				editor,
				base,
				item.kind === 'receipt'
					? { received_at: value }
					: { status_date: { audit_id: item.id, at: value } }
			);
			void close();
		} catch (e) {
			if (isConflict(e)) {
				stale = key(item);
				void close();
			} else error = errorReason(e);
		} finally {
			busy = false;
		}
	}

	function keydown(event: KeyboardEvent) {
		if (event.defaultPrevented || event.isComposing) return;
		const cancel = event.key === 'Escape';
		const submit =
			matchShortcut(event, 'Mod+Enter') ||
			(event.key === 'Enter' && event.target instanceof HTMLInputElement);
		if (!cancel && !submit) return;
		// Внутри выбора времени Ctrl/⌘+Enter не должен запускать выдачу заказа.
		event.preventDefault();
		event.stopPropagation();
		if (busy) return;
		if (cancel) void close();
		else void save();
	}
</script>

<ol>
	{#each visible as item (key(item))}
		{@const date = parseLocalDateTime(item.at)}
		{@const editing = editable && active !== null && key(active.item) === key(item)}
		<li>
			<div class="row">
				<div class="description">
					<span class="dot st-{hue(item)}" aria-hidden="true"></span>
					<div>
						<span>{item.text}</span>
						{#if item.who}<div class="author">{item.who}</div>{/if}
					</div>
				</div>
				<div class="when">
					<time class="num" datetime={item.at}>
						{#if date}
							{formatDay(date)} <b>{formatTime(date)}</b>
						{:else}
							{item.at}
						{/if}
					</time>
					{#if editable && date && item.kind !== 'warranty'}
						<span class="pencil" hidden={editing}>
							<IconButton
								icon={Pencil}
								label={t.editEvent(name(item))}
								disabled={busy}
								onclick={(e) => void begin(item, e.currentTarget as HTMLElement)}
							/>
						</span>
					{/if}
				</div>
			</div>
			{#if editing}
				<!-- Enter и Escape приходят от полей и кнопок внутри группы. -->
				<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
				<div
					class="edit"
					role="group"
					aria-label={t.editEvent(name(item))}
					bind:this={form}
					onkeydown={keydown}
				>
					<OrderDateTime
						label={item.kind === 'receipt' ? t.received : t.status}
						bind:value={
							() => value,
							(next) => {
								value = next;
								error = '';
							}
						}
						bind:invalid
						disabled={busy}
					/>
					{#if error}<div class="error" role="alert">{error}</div>{/if}
					<div class="actions">
						<Button
							variant="primary"
							icon={Check}
							aria-label={t.save}
							{busy}
							disabled={invalid || busy}
							onclick={() => void save()}
						/>
						<IconButton
							variant="secondary"
							icon={X}
							label={ru.common.cancel}
							disabled={busy}
							onclick={() => void close()}
						/>
					</div>
				</div>
			{:else if stale === key(item)}
				<div class="error" role="alert">{t.stale}</div>
			{/if}
		</li>
	{/each}
</ol>
{#if items.length > preview}
	<div>
		<Button
			size="sm"
			variant="ghost"
			icon={showAll ? ChevronUp : ChevronDown}
			aria-expanded={showAll}
			disabled={!!active && displaced}
			onclick={() => {
				expanded = !showAll;
				stale = null;
			}}
		>
			{showAll ? ru.card.foldStatuses : ru.card.allStatuses(items.length)}
		</Button>
	</div>
{/if}

<style>
	ol {
		list-style: none;
		padding: 0;
		margin: 0;
	}
	li {
		min-width: 0;
		padding-block: var(--space-2);
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	.row,
	.description,
	.when,
	.actions,
	time {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.row,
	time {
		flex-wrap: wrap;
	}
	.description {
		flex: 1 1 calc(2 * var(--space-12));
		min-width: 0;
		font-weight: 500;
		overflow-wrap: anywhere;
	}
	.dot {
		flex: none;
		width: var(--space-2);
		height: var(--space-2);
		border-radius: var(--radius-full);
		background: var(--st-dot);
	}
	.author {
		color: var(--text-3);
		font-size: var(--text-sm);
		font-weight: 400;
	}
	.when {
		margin-inline-start: auto;
	}
	time {
		justify-content: flex-end;
		row-gap: 0;
		color: var(--text-2);
	}
	b {
		color: var(--text);
		font-weight: 600;
	}
	.pencil :global(button) {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.edit {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		margin-block-start: var(--space-2);
	}
	.actions {
		justify-content: flex-end;
	}
	.error {
		color: var(--danger-text);
		font-size: var(--text-md);
	}
</style>
