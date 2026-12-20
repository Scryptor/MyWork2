<script lang="ts">
	import type { CashBook } from '$api/CashBook';
	import type { CashKind } from '$api/CashKind';
	import type { createListFilter } from '#lib/app/list-filter.svelte.js';
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import { formatMoney } from '#lib/format/money.js';
	import Button from '#lib/ui/Button.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { kinds, methods, type CashView } from './view.js';
	let {
		view,
		book,
		filter,
		onreset,
		onchange
	}: {
		view: CashView;
		book: CashBook | null;
		filter: ReturnType<typeof createListFilter>;
		onreset: () => void;
		onchange: (change: (v: CashView) => CashView) => void;
	} = $props();
	let extra = $state<boolean | null>(null);
	const active = $derived(
		view.kind !== undefined ||
			view.method !== undefined ||
			view.category !== undefined ||
			view.employee !== undefined
	);
	function reset() {
		extra = false;
		onreset();
	}
	const kindItems = [
		{ value: 'all', label: 'Все операции' },
		...Object.entries(kinds).map(([value, label]) => ({ value, label }))
	];
	const methodItems = [
		{ value: 'all', label: 'Все способы' },
		...Object.entries(methods).map(([value, label]) => ({ value, label }))
	];
	const groupFilters = [
		['category', 'Статья', 'Все статьи', 'by_category'],
		['employee', 'Сотрудник', 'Все сотрудники', 'by_employee']
	] as const;
	function options(key: 'category' | 'employee', all: string, by: 'by_employee' | 'by_category') {
		const items = (book?.[by] ?? []).map((r) => ({ value: 'v' + r.key, label: r.label }));
		const current = view[key];
		if (current !== undefined && !items.some((i) => i.value === 'v' + current)) {
			items.push({
				value: 'v' + current,
				label: current || (key === 'category' ? 'Без статьи' : 'Без входа')
			});
		}
		return [{ value: 'all', label: all }, ...items];
	}
</script>

<div class="filters">
	<div class="search">
		<TextInput
			type="search"
			ariaLabel="Поиск по кассе"
			placeholder="Клиент, № заказа, примечание"
			autocomplete="off"
			bind:value={filter.text}
			bind:ref={filter.ref}
			focusShortcut={workspaceKeys.value.filter}
			oninput={filter.typed}
		>
			{#snippet suffix()}<Kbd shortcut={workspaceKeys.value.filter} />{/snippet}
		</TextInput>
	</div>
	<Button
		icon={SlidersHorizontal}
		aria-expanded={extra ?? active}
		onclick={() => (extra = !(extra ?? active))}>Фильтры{active ? ' · включены' : ''}</Button
	>
	{#if active || filter.text.trim()}
		<Button variant="ghost" onclick={reset}>Сбросить фильтры</Button>
	{/if}
	{#if book}
		<span class="count"
			>Операций <strong class="num">{book.total}</strong>
			{#if active || view.search?.trim()}
				· Изменение по выборке <strong class="num">{formatMoney(book.selected.closing)}</strong
				>{/if}</span
		>
	{/if}
</div>
{#if extra ?? active}
	<div class="more">
		<Select
			ariaLabel="Вид операции"
			items={kindItems}
			bind:value={
				() => view.kind ?? 'all',
				(value) =>
					onchange((v) => ({
						...v,
						kind: value && value !== 'all' ? (value as CashKind) : undefined
					}))
			}
		/>
		<Select
			ariaLabel="Способ оплаты"
			items={methodItems}
			bind:value={
				() => view.method ?? 'all',
				(value) => onchange((v) => ({ ...v, method: value && value !== 'all' ? value : undefined }))
			}
		/>
		{#each groupFilters as [key, title, all, by] (key)}
			<Select
				ariaLabel={title}
				items={options(key, all, by)}
				bind:value={
					() => (view[key] === undefined ? 'all' : 'v' + view[key]),
					(value) =>
						onchange((v) => ({ ...v, [key]: value?.startsWith('v') ? value.slice(1) : undefined }))
				}
			/>
		{/each}
	</div>
{/if}

<style>
	.filters {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.search {
		flex: 1 1 var(--sidebar-width);
		max-width: var(--topbar-search-max);
		min-width: 0;
	}
	.count {
		margin-inline-start: auto;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	strong {
		color: var(--text);
	}
	.more {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: var(--space-2);
	}
	:global([data-width='sm']) .more,
	:global([data-width='xs']) .more {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	:global([data-width='xs']) .search {
		flex-basis: calc(var(--sidebar-width) * 0.75);
	}
</style>
