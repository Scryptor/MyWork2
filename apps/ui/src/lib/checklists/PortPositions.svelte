<script lang="ts">
	import { untrack } from 'svelte';
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import type { ChecklistOutline } from '$api/ChecklistOutline';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { sameValue } from '#lib/orders/merge.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Select from '#lib/ui/Select.svelte';
	import CheckIcon from './CheckIcon.svelte';
	import PortMap from './PortMap.svelte';
	import {
		arrangePorts,
		changeSide,
		isPort,
		itemLimit,
		outlines,
		portCounts,
		portPositions,
		positionError,
		sides,
		type Side
	} from './positions.js';

	let {
		item,
		items,
		outline = 'universal',
		onapply,
		onclose
	}: {
		item: ChecklistItem;
		items: ChecklistItem[];
		outline?: ChecklistOutline;
		onapply: (updated: ChecklistItem[], outline: ChecklistOutline) => void;
		onclose: () => void;
	} = $props();

	const devices = Object.entries(outlines).map(([value, label]) => ({
		value: value as ChecklistOutline,
		label
	}));
	const choices = sides.map((s) => ({ value: s.key, label: s.title }));
	let shape = $state(untrack(() => outline));
	let draft = $state.raw(untrack(() => items));
	let placed = untrack(() => items);
	let selected = $state(untrack(() => item.key));
	let moving = $state.raw<ChecklistItem[]>();
	let map: PortMap;
	const shown = $derived(moving ?? draft);
	const current = $derived(shown.find((i) => i.key === selected)!);
	const side = $derived(portPositions(shown).get(selected)?.side ?? null);
	const changed = $derived(shape !== outline || !sameValue(draft, items));

	// При ошибке длинного имени счётчики можно уменьшить и исправить состав до применения.
	let invalid = $state<{ counts: ReturnType<typeof portCounts>; error: string; full: boolean }>();
	const counts = $derived(invalid?.counts ?? portCounts(current, shown));
	const full = $derived(invalid?.full ?? (side !== null && draft.length >= itemLimit));
	const error = $derived(
		invalid?.error ??
			positionError(
				shown.filter((i, index) => i !== items[index]),
				shown
			)
	);

	function count(where: Side, delta: number) {
		map.cancel();
		const wanted = { ...counts, [where]: counts[where] + delta };
		const result = arrangePorts(current, draft, wanted, items, placed);
		if (result.error) {
			invalid = { counts: wanted, error: result.error, full: result.full };
			return;
		}
		invalid = undefined;
		draft = result.updated;
		if (!draft.some((i) => i.key === selected)) selected = result.preview[0]!.key;
	}

	function select(key: string) {
		if (invalid || moving) return;
		selected = key;
	}

	function accept(updated: ChecklistItem[]) {
		draft = placed = updated;
	}

	function place(next: Side | null) {
		if (!next || next === side) return;
		map.cancel();
		accept(changeSide(draft, selected, next));
	}

	function chooseShape(next: ChecklistOutline | null) {
		if (!next || next === shape) return;
		map.cancel();
		shape = next;
	}

	function apply() {
		if (changed && !error && !moving) onapply(draft, shape);
	}
	$effect(() => submitShortcut(apply));
</script>

<Dialog open title="Расположение разъёмов" size="lg" {onclose}>
	<div class="content">
		<div class="summary">
			<h3 aria-live="polite">
				<CheckIcon icon={current.icon} size={20} />
				<span>{current.label}</span>
			</h3>
			<Select
				ariaLabel="Вид устройства"
				items={devices}
				bind:value={() => shape, chooseShape}
				disabled={!!moving}
			/>
		</div>
		<div inert={!!invalid}>
			<PortMap
				bind:this={map}
				items={draft}
				outline={shape}
				{selected}
				onselect={select}
				onmove={accept}
				onpreview={(preview) => (moving = preview)}
			/>
		</div>
		<div class="settings">
			<Select
				label="Сторона"
				placeholder="Без расположения"
				items={choices}
				bind:value={() => side, place}
				disabled={!!moving || !!invalid}
			/>
			<div class="description">
				<p>По бокам считайте снизу вверх, по горизонтали — слева направо.</p>
				{#if full}<span role="status">Лимит в {itemLimit} пунктов</span>{/if}
			</div>
		</div>
		<div class="grid">
			{#each sides as entry (entry.key)}
				{@const n = counts[entry.key]}
				<div class="side" class:active={n > 0}>
					<span>{entry.title}</span>
					<IconButton
						icon={Minus}
						variant="secondary"
						label={'Убрать ' + entry.title.toLowerCase()}
						disabled={!n || !!moving}
						onclick={() => count(entry.key, -1)}
					/>
					<b class="num" aria-live="polite">{n}</b>
					<IconButton
						icon={Plus}
						variant="secondary"
						label={'Добавить ' + entry.title.toLowerCase()}
						disabled={full || !!moving}
						onclick={() => count(entry.key, 1)}
					/>
				</div>
			{/each}
		</div>
		{#if error}<p role="alert">{error}</p>{/if}
		<ul aria-label="Разъёмы в чек-листе">
			{#each shown.filter(isPort) as entry (entry.key)}
				<li>
					<button
						type="button"
						aria-pressed={entry.key === selected}
						disabled={!!invalid || !!moving}
						onclick={() => map.choose(entry.key)}
					>
						<CheckIcon icon={entry.icon} size={16} />{entry.label}
					</button>
				</li>
			{/each}
		</ul>
	</div>
	{#snippet footer()}
		<Button onclick={onclose}>{ru.common.cancel}</Button>
		<Button variant="primary" onclick={apply} disabled={!changed || !!error || !!moving}
			>Применить</Button
		>
	{/snippet}
</Dialog>

<style>
	.content {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: minmax(0, 1fr);
	}
	.summary,
	.settings {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		align-items: center;
		gap: var(--space-3);
	}
	h3,
	.side,
	ul,
	li button {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	h3 {
		margin: 0;
		color: var(--accent-text);
		overflow-wrap: anywhere;
		font-size: var(--text-lg);
	}
	h3 :global(svg),
	li :global(svg) {
		flex: none;
	}
	.description {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 11rem), 1fr));
		gap: var(--space-2);
	}
	.side {
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		padding: var(--space-1);
		gap: var(--space-1);
	}
	.side.active,
	li button[aria-pressed='true'] {
		color: var(--accent-text);
		background: var(--accent-soft);
		border-color: var(--accent);
	}
	.side span {
		flex: 1;
		font-weight: 500;
		margin-inline-start: var(--space-1);
	}
	.side b {
		min-width: var(--space-4);
		text-align: center;
	}
	p,
	ul {
		margin: 0;
	}
	[role='alert'] {
		color: var(--danger-text);
	}
	ul {
		flex-wrap: wrap;
		list-style: none;
		padding: var(--space-1);
		max-height: 6rem;
		overflow: auto;
	}
	li {
		max-width: 100%;
	}
	li button {
		background: var(--surface-2);
		color: var(--text-2);
		padding: var(--space-1) var(--space-2);
		border-radius: var(--radius-md);
		border: 1px solid var(--border);
		cursor: pointer;
		min-height: var(--control-md);
		overflow-wrap: anywhere;
		font: inherit;
		font-size: var(--text-sm);
		text-align: start;
	}
	li button:hover {
		border-color: var(--accent);
	}
	:global([data-width='xs']) h3 {
		order: 1;
	}
	:global([data-width='xs']) .settings,
	:global([data-width='xs']) .summary {
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-1);
	}
</style>
