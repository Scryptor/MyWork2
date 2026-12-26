<script lang="ts">
	import { onDestroy } from 'svelte';
	import HandCoins from '@lucide/svelte/icons/hand-coins';
	import type { Order } from '$api/Order';
	import type { WarrantyRefund } from '$api/WarrantyRefund';
	import { warrantyRefund } from '#lib/api/cash.js';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { isoDay } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import OperationDialog from '#lib/cash/OperationDialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import type { OrderEditor } from './editor.svelte.js';
	import { sessionGuard } from './write-context.js';

	let { order, editor }: { order: Order; editor?: OrderEditor } = $props();
	let preview = $state.raw<WarrantyRefund | null>(null);
	let busy = $state(false);
	let failure = $state('');
	let success = $state('');
	const controller = new AbortController();
	onDestroy(() => controller.abort());

	async function open() {
		if (busy || preview) return;
		const sameSession = sessionGuard();
		const id = order.id;
		busy = true;
		failure = '';
		success = '';
		try {
			if (editor && !(await editor.flush())) {
				failure = ru.devices.saveOrderFirst;
				return;
			}
			if (controller.signal.aborted || !sameSession() || id !== order.id) return;
			const data = await warrantyRefund(id, controller.signal);
			if (controller.signal.aborted || !sameSession()) return;
			const current = editor?.order ?? order;
			if (
				!data.payments.length ||
				data.warranty_id !== current.id ||
				data.warranty_version !== current.version ||
				data.order_id !== current.device?.related_order_id
			) {
				failure = 'Гарантийный заказ изменился. Обновите карточку и проверьте решение.';
				return;
			}
			preview = data;
		} catch (e) {
			if (!controller.signal.aborted) failure = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<div class="refund">
	<Button size="sm" icon={HandCoins} {busy} onclick={() => void open()}
		>Вернуть деньги за предыдущий ремонт</Button
	>
</div>
{#if failure}<Callout tone="warning">{failure}</Callout>{/if}
{#if success}<Callout tone="success">{success}</Callout>{/if}
{#if preview && preview.payments[0]}
	<OperationDialog
		action={{ kind: 'warranty_refund', expected: preview, point: preview.payments[0].point_id }}
		today={isoDay(serverClock.now())}
		onclose={() => (preview = null)}
		ondone={(operation) => {
			if (operation.kind === 'warranty_refund') {
				success = `Возврат по заказу № ${operation.expected.order_id} записан. Выдано ${formatMoney(operation.amount)}. Долга нет.`;
			}
			preview = null;
		}}
	/>
{/if}

<style>
	.refund :global(button) {
		max-width: 100%;
		white-space: normal;
		height: auto;
		text-align: left;
	}
</style>
