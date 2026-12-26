<script lang="ts">
	import type { Order } from '$api/Order';
	import type { WarrantyState } from '$api/WarrantyState';
	import { decideWarranty } from '#lib/api/devices.js';
	import { errorReason } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import WarrantyRefund from './WarrantyRefund.svelte';
	import type { OrderEditor } from './editor.svelte.js';

	let { order, editor, readonly }: { order: Order; editor?: OrderEditor; readonly: boolean } =
		$props();
	type Result = Exclude<WarrantyState, 'pending'>;
	const t = ru.devices;
	const explanation: Record<WarrantyState, string> = {
		pending: 'Сначала запишите результат диагностики. До решения оплата и выдача закрыты.',
		covered: 'Для клиента ремонт бесплатный. Списанные детали и расходы учитываются в этом заказе.',
		extras:
			'Укажите в цене только согласованные платные работы и детали. Гарантийная часть для клиента бесплатна.',
		rejected:
			'Можно согласовать платный ремонт или выдать устройство без ремонта. Оплата исходного заказа не изменится.',
		no_fault:
			'При выдаче выберите вариант без ремонта. Укажите стоимость диагностики, если её согласовали.'
	};
	const choices: Result[] = ['covered', 'extras', 'rejected', 'no_fault'];
	const options = choices.map((value) => ({ value, label: t[value] }));
	const decisionState = $derived(order.device?.warranty_state);
	const issued = $derived(
		app.statusById(editor?.order.status_id ?? order.status_id)?.kind === 'issued'
	);
	const editable = $derived(!readonly && !!editor && app.can('orders_edit') && !issued);
	let open = $state(false);
	let busy = $state(false);
	let failure = $state('');
	let result = $state<Result | null>(null);
	let conclusion = $state('');
	let expectedVersion = 0;
	let previous: Order['device'] = null;
	async function edit() {
		const ed = editor;
		if (!ed || busy || !editable) return;
		busy = true;
		failure = '';
		try {
			if (!(await ed.flush())) {
				failure = t.saveOrderFirst;
				return;
			}
			if (ed !== editor || !editable) return;
			const ref = ed.order.device;
			if (!ref?.warranty_state) return;
			result = ref.warranty_state === 'pending' ? null : ref.warranty_state;
			conclusion = ref.conclusion;
			previous = ref;
			expectedVersion = ed.order.version;
			open = true;
		} catch (e) {
			failure = errorReason(e);
		} finally {
			busy = false;
		}
	}
	async function save() {
		const ed = editor;
		if (!ed || busy || !editable || !open) return;
		if (!result || !conclusion.trim()) {
			failure = 'Выберите результат и запишите заключение мастера';
			return;
		}
		const decision = { state: result, conclusion: conclusion.trim() };
		const id = ed.order.id;
		failure = '';
		busy = true;
		try {
			await ed.run((version) => decideWarranty(id, version, decision), { expectedVersion });
			open = false;
		} catch (e) {
			failure = errorReason(e);
			// После 409 редактор перечитывает заказ. Новую версию принимаем только
			// с пояснением для мастера. Набранное решение само повторно не отправляется.
			if (
				isConflict(e) &&
				ed === editor &&
				ed.order.id === id &&
				ed.order.version > expectedVersion
			) {
				const fresh = ed.order.device;
				if (issued) failure = t.warrantyIssued;
				else if (fresh?.warranty_state) {
					const changed =
						previous?.warranty_state !== fresh.warranty_state ||
						previous.conclusion !== fresh.conclusion;
					failure = changed
						? t.warrantyChanged(t[fresh.warranty_state], fresh.conclusion)
						: t.warrantyCheck;
					previous = fresh;
					expectedVersion = ed.order.version;
				}
			}
		} finally {
			busy = false;
		}
	}
	$effect(() => {
		if (open) return submitShortcut(() => void save());
	});
</script>

{#if decisionState && order.device?.related_order_id}
	<section
		class="decision"
		class:pending={decisionState === 'pending'}
		aria-label="Решение по гарантии"
	>
		<div class="top">
			<strong>{t[decisionState]}</strong>
			<span class="num">{t.source(order.device.related_order_id)}</span>
		</div>
		{#if order.device.conclusion}<p>{order.device.conclusion}</p>{/if}
		{#if app.statusById(order.status_id)?.kind !== 'issued'}<span>{explanation[decisionState]}</span
			>{/if}
		{#if failure && !open}<Callout tone="danger">{failure}</Callout>{/if}
		{#if editable}
			<div>
				<Button
					size="sm"
					variant={decisionState === 'pending' ? 'primary' : 'secondary'}
					busy={busy && !open}
					onclick={() => void edit()}
				>
					{decisionState === 'pending' ? 'Указать решение' : 'Изменить решение'}
				</Button>
			</div>
		{/if}
		{#if !readonly && order.deleted_at === null && decisionState !== 'pending' && app.warrantyRefundSupported && app.can('orders_edit') && app.can('cash_view') && app.can('cash_manage') && app.can('cash')}
			<WarrantyRefund {order} {editor} />
		{/if}
	</section>
	<Dialog bind:open title="Решение по гарантии" detail={`№ ${order.id}`} dismissible={!busy}>
		<div class="form">
			{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
			<span>{t.source(order.device.related_order_id)} · {order.malfunction}</span>
			<Select
				label="Результат проверки"
				items={options}
				bind:value={result}
				required
				disabled={busy || !editable}
			/>
			{#if result}<Callout tone="info">{explanation[result]}</Callout>{/if}
			<Textarea
				label="Заключение мастера"
				bind:value={conclusion}
				minRows={4}
				disabled={busy}
				required
				hint="Текст попадёт в акт для клиента."
			/>
		</div>
		{#snippet footer()}
			<Button
				disabled={busy}
				onclick={() => {
					failure = '';
					open = false;
				}}>{ru.common.cancel}</Button
			>
			<Button
				variant="primary"
				shortcut="Mod+Enter"
				{busy}
				disabled={!editable}
				onclick={() => void save()}>Сохранить решение</Button
			>
		{/snippet}
	</Dialog>
{/if}

<style>
	.decision,
	.form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.decision {
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.pending {
		background: var(--accent-soft);
		border-color: var(--accent);
	}
	.top {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-1);
	}
	span {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	p {
		margin: 0;
		white-space: pre-wrap;
	}
	.form {
		gap: var(--space-3);
	}
</style>
