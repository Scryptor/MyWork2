<script lang="ts">
	import MonitorCheck from '@lucide/svelte/icons/monitor-check';
	import { listDiagnostics } from '#lib/api/diagnostics.js';
	import Button from '#lib/ui/Button.svelte';
	import { ru } from '#lib/i18n/ru.js';
	import { inbox, lostAccess, openDiagnostics } from './inbox.svelte.js';

	let { orderId }: { orderId: number } = $props();
	const t = ru.pcDiagnostics;
	let counts = $state.raw<{ id: number; waiting: number; total: number } | null>(null);
	$effect(() => {
		if (!inbox.active) return;
		void inbox.sync;
		const id = orderId;
		const controller = new AbortController();
		const { signal } = controller;
		listDiagnostics({ order_id: id, limit: 1 }, signal).then(
			(page) => {
				if (!signal.aborted) counts = { id, waiting: page.waiting.length, total: page.total };
			},
			(error) => {
				if (!signal.aborted) {
					counts = null;
					lostAccess(error);
				}
			}
		);
		return () => controller.abort();
	});
</script>

{#if inbox.active}
	<div class="entry">
		<Button
			size="sm"
			icon={MonitorCheck}
			aria-label={t.forOrder(orderId)}
			onclick={() => openDiagnostics(orderId)}>{t.title}</Button
		>
		{#if counts?.id === orderId}
			{#if counts.waiting}<strong>Входящих {counts.waiting}</strong>{/if}
			{#if counts.total}<span>Принято {counts.total}</span>{/if}
		{/if}
	</div>
{/if}

<style>
	.entry {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
		font-size: var(--text-sm);
		color: var(--text-2);
		margin-top: var(--space-2);
	}
	strong {
		color: var(--accent-text);
	}
</style>
