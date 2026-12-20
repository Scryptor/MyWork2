<!-- Три последние записи журнала в панели заказа, полная история открывается в карточке. -->
<script lang="ts">
	import { latestCommentId } from './comment-drafts.svelte.js';
	import { resolve } from '$app/paths';
	import History from '@lucide/svelte/icons/history';
	import type { AuditEntry } from '$api/AuditEntry';
	import { orderHistory } from '#lib/api/orders.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Timeline from '#lib/ui/Timeline.svelte';
	import { historyItems } from './history.js';

	const LIMIT = 3;

	let {
		orderId,
		version,
		refresh = 0,
		onall
	}: {
		orderId: number;
		/** A new version is a new entry: the list is asked again. */
		version: number;
		/** Another reason to ask again: a part written off or given back leaves the version as it is. */
		refresh?: number;
		/** Переход в полную карточку заказа. */
		onall: (e: MouseEvent) => void;
	} = $props();

	let entries = $state.raw<AuditEntry[] | null>(null);
	let failed = $state(false);
	let attempt = $state(0);

	$effect(() => {
		const id = orderId;
		void version;
		void refresh;
		void attempt;
		latestCommentId(id);
		let current = true;
		orderHistory(id, { limit: LIMIT }).then(
			(page) => {
				if (!current) return;
				entries = page.items;
				failed = false;
			},
			() => {
				if (current) failed = entries === null;
			}
		);
		return () => {
			current = false;
		};
	});
</script>

<Disclosure
	title={ru.order.history}
	icon={History}
	meta={failed ? ru.order.historyFailed : undefined}
	expanded
>
	{#if failed}
		<Button size="sm" onclick={() => attempt++}>{ru.common.retry}</Button>
	{:else if entries}
		<Timeline
			items={historyItems(entries)}
			now={serverClock.now()}
			emptyText={ru.order.historyEmpty}
		/>
	{/if}
	<a class="all" href={resolve(`orders/${orderId}`)} onclick={onall}>{ru.order.allHistory}</a>
</Disclosure>

<style>
	.all {
		align-self: flex-start;
		color: var(--accent);
		font-size: var(--text-sm);
	}
</style>
