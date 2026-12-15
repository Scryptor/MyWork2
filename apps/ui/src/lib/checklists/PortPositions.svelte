<script lang="ts">
	import { untrack } from 'svelte';
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import CheckIcon from './CheckIcon.svelte';
	import { arrangePorts, itemLimit, portCounts, portName, sides } from './positions.js';

	let {
		item,
		items,
		onapply,
		onclose
	}: {
		item: ChecklistItem;
		items: ChecklistItem[];
		onapply: (updated: ChecklistItem[]) => void;
		onclose: () => void;
	} = $props();

	const initial = untrack(() => portCounts(item, items));
	let counts = $state({ ...initial });
	const changed = $derived(sides.some((side) => initial[side.key] !== counts[side.key]));
	const result = $derived(arrangePorts(item, items, counts));
	const total = $derived(Object.values(counts).reduce((a, b) => a + b, 0));

	function apply() {
		if (changed && !result.error) onapply(result.updated);
	}
	$effect(() => submitShortcut(apply));
</script>

<Dialog open title="Расположение разъёмов" {onclose}>
	<div class="content">
		<div class="summary">
			<CheckIcon icon={item.icon} size={20} /><strong>{portName(item)}</strong><span
				>Указано <b class="num">{total}</b></span
			>
		</div>
		<div class="grid">
			{#each sides as side (side.key)}
				{@const count = counts[side.key]}
				<div class="side" class:active={count > 0}>
					<span>{side.title}</span>
					<IconButton
						icon={Minus}
						variant="secondary"
						label={'Убрать ' + side.title.toLowerCase()}
						disabled={!count}
						onclick={() => counts[side.key]--}
					/>
					<b class="num" aria-live="polite">{count}</b>
					<IconButton
						icon={Plus}
						variant="secondary"
						label={'Добавить ' + side.title.toLowerCase()}
						disabled={result.full}
						onclick={() => counts[side.key]++}
					/>
				</div>
			{/each}
		</div>
		<p>
			Смотрите на устройство спереди. Считайте разъёмы слева направо, на боковых гранях — от
			переднего края к заднему.
		</p>
		{#if result.error}
			<p role="alert">{result.error}</p>
		{:else}
			<div class="preview">
				<strong>{total ? 'В чек-листе' : 'Один пункт без указания стороны'}</strong>
				{#if result.full}<span role="status">Лимит в {itemLimit} пунктов</span>{/if}
				<ul>
					{#each result.preview as entry (entry.key)}
						<li>{entry.label}</li>
					{/each}
				</ul>
			</div>
		{/if}
	</div>
	{#snippet footer()}
		<Button onclick={onclose}>{ru.common.cancel}</Button>
		<Button variant="primary" onclick={apply} disabled={!changed || !!result.error}
			>Применить</Button
		>
	{/snippet}
</Dialog>

<style>
	.content {
		display: grid;
		gap: var(--space-3);
	}
	.summary,
	.side,
	ul {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.summary {
		color: var(--accent-text);
	}
	.summary strong {
		flex: 1;
		overflow-wrap: anywhere;
		font-size: var(--text-lg);
	}
	.summary span,
	p {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 13rem), 1fr));
		gap: var(--space-2);
	}
	.side {
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		padding: var(--space-2);
		gap: var(--space-1);
	}
	.side.active {
		color: var(--accent-text);
		background: var(--accent-soft);
		border-color: var(--accent);
	}
	.side span {
		flex: 1;
		font-weight: 500;
	}
	.side b {
		min-width: var(--space-5);
		text-align: center;
	}
	p,
	ul {
		margin: 0;
	}
	[role='alert'] {
		color: var(--danger-text);
	}
	[role='status'] {
		color: var(--text-2);
		margin-inline-start: var(--space-2);
	}
	.preview {
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
		font-size: var(--text-sm);
	}
	ul {
		flex-wrap: wrap;
		align-content: flex-start;
		list-style: none;
		padding: 0;
		margin-top: var(--space-2);
		height: 5.75rem;
		overflow: auto;
	}
	li {
		padding: var(--space-1) var(--space-2);
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		overflow-wrap: anywhere;
	}
</style>
