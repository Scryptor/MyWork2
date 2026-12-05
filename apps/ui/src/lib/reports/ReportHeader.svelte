<script lang="ts">
	import FileSpreadsheet from '@lucide/svelte/icons/file-spreadsheet';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';

	let {
		orders,
		exporting = false,
		disabled = false,
		onexport
	}: {
		orders: boolean;
		exporting?: boolean;
		disabled?: boolean;
		onexport: () => void;
	} = $props();
</script>

<header>
	<h1>{ru.reports.title}</h1>
	{#if orders && app.can('data_export')}
		<Button
			icon={FileSpreadsheet}
			busy={exporting}
			disabled={disabled || exporting}
			onclick={onexport}
		>
			{ru.reports.toExcel}
		</Button>
	{/if}
</header>

<style>
	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
	}
	h1 {
		margin: 0;
		color: var(--text);
		font-size: var(--text-2xl);
		line-height: var(--leading-tight);
	}
</style>
