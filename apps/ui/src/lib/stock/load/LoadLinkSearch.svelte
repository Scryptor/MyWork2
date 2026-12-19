<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import type { StockItemRef } from '$api/StockItemRef';
	import { listStock } from '#lib/api/stock.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { catalogList } from '../catalog/catalog-list.svelte.js';

	let { onclose, onpick }: { onclose: () => void; onpick: (target: StockItemRef) => void } =
		$props();
	// Пользователь вводит запрос сам. Содержимое прайса не подставляем в URL поиска склада.
	let query = $state('');
	const results = catalogList(() => ({ query: query.trim(), as_text: true }), listStock);
	const list = $derived(results.list);
</script>

<Dialog open {onclose} title="Связать с позицией" size="lg">
	<div class="search">
		<TextInput
			type="search"
			ariaLabel="Поиск по всему складу"
			placeholder="Артикул или название позиции"
			bind:value={query}
			autocomplete="off"
			error={results.tooLong ? 'Введите не больше 200 знаков' : undefined}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>
		{#each list.rows as item (item.id)}
			<Button variant="ghost" onclick={() => onpick({ id: item.id, version: item.version })}>
				<strong>{ru.stock.load.link(item.id)}</strong>
				<span>{[item.display_name, item.model, item.color].filter(Boolean).join(' · ')}</span>
			</Button>
		{/each}
		{#if list.error}
			<div role="alert">{list.error.message}</div>
			<Button onclick={results.retry}>{ru.common.retry}</Button>
		{:else if !results.tooLong}
			{#if results.loading}<span role="status">{ru.common.loading}</span>
			{:else if list.total > list.rows.length}<Button onclick={list.loadMore}
					>{ru.stock.catalog.more}</Button
				>
			{:else if !list.total}<span role="status">{ru.common.nothingFound}</span>{/if}
		{/if}
	</div>
</Dialog>

<style>
	.search {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	.search :global(.btn) {
		text-align: left;
		justify-content: flex-start;
		white-space: normal;
		height: auto;
		min-height: var(--control-md);
		padding-block: var(--space-2);
		overflow-wrap: anywhere;
		border-top: 1px solid var(--border);
	}
	.search :global(.btn .text) {
		display: grid;
		gap: var(--space-1);
	}
	strong {
		color: var(--accent-text);
	}
	:global([data-width='xs']) .search :global(:is(.btn, .mw-box)) {
		min-height: var(--touch-target);
	}
</style>
