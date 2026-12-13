<script lang="ts">
	import { onMount } from 'svelte';
	import type { StockCategory } from '$api/StockCategory';
	import type { StockDistribution } from '$api/StockDistribution';
	import type { StockDistributionGroup } from '$api/StockDistributionGroup';
	import { stockDistribution, distributeStock } from '#lib/api/stock.js';
	import { errorReason } from '#lib/api/client.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { countLabel } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import { categoryPath, suggestCategory } from './categories.js';
	import StockCategoryPicker from './StockCategoryPicker.svelte';

	let {
		categories,
		onsaved,
		onclose
	}: { categories: StockCategory[]; onsaved: () => void; onclose: () => void } = $props();
	const t = ru.stock.distribution;
	let preview = $state.raw<StockDistribution | null>(null);
	let choices = $state<
		{ group: StockDistributionGroup; selected: boolean; target: number | null; choosing: boolean }[]
	>([]);
	let busy = $state(false);
	let failed = $state('');
	let request: AbortController | undefined;
	const selected = $derived(choices.filter((c) => c.selected));
	const amount = $derived(selected.reduce((n, c) => n + c.group.items.length, 0));
	const left = $derived((preview?.uncategorized ?? 0) - amount);

	async function load() {
		request?.abort();
		const controller = new AbortController();
		request = controller;
		failed = '';
		preview = null;
		try {
			const next = await stockDistribution(controller.signal);
			if (controller.signal.aborted) return;
			preview = next;
			// После конфликта сохраняем решения только для прежнего состава.
			// Новые и изменённые группы требуют явного выбора.
			const previous = new Map(choices.map((c) => [c.group.id, c]));
			const existing = new Set(categories.map((c) => c.id));
			choices = next.groups.map((group) => {
				const old = previous.get(group.id);
				const same =
					old &&
					(old.target === null || existing.has(old.target)) &&
					old.group.items.length === group.items.length &&
					group.items.every(
						({ id, version }, i) =>
							old.group.items[i]?.id === id && old.group.items[i]?.version === version
					);
				return {
					group,
					selected: same ? old.selected : previous.size === 0,
					target: same
						? (old.target ?? group.category_id)
						: (group.category_id ??
							suggestCategory(categories, group.device_type, group.part_type)),
					choosing: false
				};
			});
		} catch (e) {
			if (!controller.signal.aborted) failed = errorReason(e);
		}
	}
	onMount(() => {
		void load();
		return () => request?.abort();
	});
	$effect(() => submitShortcut(() => void save()));
	async function save() {
		if (!preview || !amount || busy || failed) return;
		busy = true;
		try {
			await distributeStock({
				token: preview.token,
				targets: selected.map(({ group, target }) => ({ group_id: group.id, category_id: target }))
			});
			onsaved();
		} catch (e) {
			failed = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog open title={t.title} size="lg" dismissible={!busy} {onclose}>
	{#if failed}
		<Callout tone="danger"
			>{failed}
			{#snippet actions()}<Button size="sm" onclick={load}>{t.reload}</Button>{/snippet}
		</Callout>
	{:else if !preview}
		<Skeleton />
	{:else if !choices.length}
		<p>{preview.uncategorized ? t.noMatch : t.done}</p>
	{:else}
		<p>{t.intro}</p>
		<div class="headings"><span>{t.source}</span><span>{t.target}</span></div>
		{#each choices as choice (choice.group.id)}
			{@const g = choice.group}
			<div class="group">
				<div class="source">
					<Checkbox
						bind:checked={choice.selected}
						label={g.device_type + ' · ' + g.part_type}
						disabled={busy}
					/>
					<details>
						<summary>{countLabel(g.items.length, ru.stock.forms)}</summary>
						<ul>
							{#each g.items as item (item.id)}<li>
									{ru.stock.article(item.id)} · {item.display_name}
								</li>{/each}
						</ul>
					</details>
				</div>
				<div class="target">
					{#if choice.choosing && choice.selected}
						<StockCategoryPicker
							{categories}
							suggested
							value={choice.target}
							onchange={(id) => {
								choice.target = id ?? g.category_id;
								choice.choosing = false;
							}}
							readonly={busy}
						/>
						<Button
							size="sm"
							variant="ghost"
							disabled={busy}
							onclick={() => (choice.choosing = false)}>{ru.common.cancel}</Button
						>
					{:else}
						<span
							>{choice.target !== null
								? categoryPath(categories, choice.target)
								: g.device_type + ' › ' + g.part_type}</span
						>
						{#if choice.target === null}<small>{t.newBranch}</small>{/if}
						<Button
							size="sm"
							variant="ghost"
							disabled={busy || !choice.selected}
							onclick={() => (choice.choosing = true)}>{t.change}</Button
						>
					{/if}
				</div>
			</div>
		{/each}
	{/if}
	{#snippet footer()}
		<div class="controls">
			{#if preview && !failed && choices.length}<span>{t.remaining} · {left}</span>{/if}
			<Button disabled={busy} onclick={onclose}>{ru.common.cancel}</Button>
			{#if preview && choices.length && !failed}
				<Button variant="primary" {busy} disabled={!amount} onclick={save}
					>{t.apply} {countLabel(amount, t.forms)}</Button
				>
			{/if}
		</div>
	{/snippet}
</Dialog>

<style>
	p {
		margin: 0 0 var(--space-3);
		color: var(--text-2);
	}
	.headings,
	.group {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(14rem, 100%), 1fr));
		gap: var(--space-3);
	}
	.headings {
		color: var(--text-3);
		font-size: var(--text-sm);
		font-weight: 600;
		padding-bottom: var(--space-1);
	}
	:global([data-width='xs']) .headings {
		display: none;
	}
	.group {
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.source,
	.target {
		min-width: 0;
	}
	.target {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-1);
	}
	.target :global(.field) {
		width: 100%;
	}
	.target :global(.btn) {
		color: var(--accent-text);
	}
	details {
		margin-left: var(--space-6);
	}
	small,
	details,
	.controls span {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	summary {
		cursor: pointer;
		color: var(--accent-text);
	}
	ul {
		padding: 0;
		list-style: none;
		margin: var(--space-1) 0;
	}
	.controls {
		width: 100%;
		display: flex;
		align-items: center;
		justify-content: flex-end;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.controls span {
		margin-right: auto;
	}
</style>
