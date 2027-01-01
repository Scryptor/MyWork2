<script lang="ts">
	import type { DeviceSerialMatch } from '$api/DeviceSerialMatch';
	import { formatDate } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { deviceOf } from '#lib/orders/view.js';
	import Button from '#lib/ui/Button.svelte';
	import Section from '#lib/ui/Section.svelte';

	let {
		matches,
		onopen,
		oncompare,
		busy = false
	}: {
		matches: DeviceSerialMatch[];
		onopen: (id: number) => void;
		oncompare?: (row: DeviceSerialMatch) => void;
		busy?: boolean;
	} = $props();
	const t = ru.devices;
</script>

{#if matches?.length}
	<Section region title={t.serialMatches(matches.length)}>
		<p>{t.matchHint}</p>
		<ol>
			{#each matches as row (row.order_id)}
				<li>
					<div class="line">
						<button type="button" class="num" disabled={busy} onclick={() => onopen(row.order_id)}
							>№ {row.order_id}</button
						>
						<span class="num">{formatDate(row.received_at)}</span>
						{#if oncompare}
							<Button
								size="sm"
								disabled={busy}
								aria-label={t.compareOrder(row.order_id)}
								onclick={() => oncompare?.(row)}>{t.compare}</Button
							>
						{/if}
					</div>
					<strong>{deviceOf(row) || ru.intake.device} · {row.serial}</strong>
					{#if row.malfunction}<p class="fault">{row.malfunction}</p>{/if}
					{#if row.work_done}<p>{row.work_done}</p>{/if}
				</li>
			{/each}
		</ol>
	</Section>
{/if}

<style>
	ol,
	li {
		display: grid;
		gap: var(--space-2);
		min-width: 0;
	}
	ol,
	p {
		margin: 0;
	}
	ol {
		list-style: none;
		padding: 0;
	}
	li {
		gap: var(--space-1);
		padding: var(--space-3);
		border: 1px dashed var(--border);
		border-radius: var(--radius-md);
		overflow-wrap: anywhere;
	}
	.line,
	p {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.line {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.line span {
		margin-inline-end: auto;
	}
	button {
		padding: 0;
		background: none;
		border: 0;
		color: var(--accent-text);
		font-size: var(--text-md);
		font-weight: 600;
		text-decoration: underline;
		cursor: pointer;
	}
	.fault {
		color: var(--text);
		font-size: var(--text-md);
	}
</style>
