<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import Check from '@lucide/svelte/icons/check';
	import MonitorCheck from '@lucide/svelte/icons/monitor-check';
	import type { DiagnosticDecision } from '$api/DiagnosticDecision';
	import type { DiagnosticTarget } from '$api/DiagnosticTarget';
	import type { DiagnosticView } from '$api/DiagnosticView';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { decideDiagnostic, diagnosticView, diagnosticTarget } from '#lib/api/diagnostics.js';
	import { formatPrecise } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { assignment, sourceChanged } from './review.js';
	import { inbox, lostAccess } from './inbox.svelte.js';
	import Target from './Target.svelte';
	import Preview from './Preview.svelte';

	let {
		id,
		orderId,
		canMove,
		pending
	}: { id: number; orderId: number | null; canMove: boolean; pending: boolean } = $props();
	const t = ru.pcDiagnostics;
	const lifetime = new AbortController();
	let reading: AbortController | undefined;
	let initial = $state.raw<DiagnosticTarget | null>(null);
	let report = $state.raw<DiagnosticView | null>(null);
	let choice = $state.raw<DiagnosticTarget | null>(null);
	let confirmed = $state(false);
	let move = $state(false);
	let changed = $state(false);
	let comment = $state('');
	let reason = $state('');
	let reject = $state(false);
	let sending = $state(false);
	let problem = $state('');
	const receipt = $derived(initial?.receipt);
	const waiting = $derived(receipt?.state === 'pending');
	const locked = $derived(sending || !!problem);
	const destination = $derived(
		waiting ? (choice?.selected?.id ?? null) : (receipt?.order_id ?? null)
	);
	const decision = $derived(
		receipt && !locked && (!move || canMove)
			? assignment(receipt, choice, confirmed, move ? reason : comment, move)
			: null
	);
	const title = $derived(move ? 'Перенос отчёта' : waiting ? t.review : t.title);
	const message = $derived(move ? reason : comment);
	const invalid = $derived(Array.from(message.trim()).some((c) => c !== '\n' && /\p{Cc}/u.test(c)));

	function switchMode(transfer: boolean) {
		if (sending) return;
		move = transfer;
		changed = false;
		confirmed = false;
		problem = '';
		reason = '';
		choice = transfer ? null : initial;
	}
	$effect(() => {
		if (!canMove && move && !sending) untrack(() => switchMode(false));
	});

	async function reload(suggested: number | null = orderId, refreshSource = false) {
		if (sending || lifetime.signal.aborted) return;
		reading?.abort();
		const controller = (reading = new AbortController());
		const { signal } = controller;
		problem = '';
		confirmed = false;
		reject = false;
		if (move) {
			reason = '';
			changed = refreshSource;
		}
		choice = null;
		initial = null;
		report = null;
		try {
			const [data, selection] = await Promise.all([
				diagnosticView(id, signal),
				diagnosticTarget(id, suggested, signal)
			]);
			if (signal.aborted) return;
			// Оригинал неизменяем, меняются решение и привязка. Никогда не
			// показываем более раннюю версию квитанции поверх нового решения.
			if (selection.receipt.version < data.receipt.version) {
				problem = t.receivedElsewhere;
				return;
			}
			if (selection.receipt.state !== 'accepted') move = false;
			initial = selection;
			report = { ...data, receipt: selection.receipt };
			if (!move) choice = selection;
		} catch (e) {
			if (!signal.aborted && !lostAccess(e))
				problem = e instanceof ApiError && e.status === 404 ? t.receivedElsewhere : errorReason(e);
		} finally {
			if (reading === controller) reading = undefined;
		}
	}
	onMount(() => {
		void reload();
		return () => {
			lifetime.abort();
			reading?.abort();
		};
	});

	// Ожидающий отчёт мог исчезнуть из очереди у другого сотрудника.
	// Для уже принятого проверяем только квитанцию, без повторного чтения архива.
	let seen = untrack(() => inbox.sync);
	$effect(() => {
		const next = inbox.sync;
		if (seen === next) return;
		seen = next;
		if (!receipt || sending || problem) return;
		if (waiting) {
			if (pending && !inbox.pending.some((row) => row.receipt.id === id))
				void untrack(() => reload(null));
			return;
		}
		const shown = initial;
		const controller = new AbortController();
		const { signal } = controller;
		diagnosticTarget(id, null, signal).then(
			(fresh) => {
				if (!signal.aborted && shown && sourceChanged(shown, fresh)) void reload(null, true);
			},
			(e) => {
				if (!signal.aborted && !lostAccess(e) && e instanceof ApiError && e.status === 404)
					void reload(null);
			}
		);
		return () => controller.abort();
	});

	async function submit(action: DiagnosticDecision | null) {
		if (!action || locked || lifetime.signal.aborted) return;
		sending = true;
		try {
			const result = await decideDiagnostic(id, action);
			if (lifetime.signal.aborted) return;
			inbox.result(
				result.id,
				result.state === 'rejected'
					? 'Отчёт отклонён'
					: action.kind === 'move'
						? `Отчёт перенесён в заказ № ${result.order_id}`
						: `Отчёт принят в заказ № ${result.order_id}`
			);
			void inbox.refresh(false);
			inbox.back();
		} catch (e) {
			if (lifetime.signal.aborted || lostAccess(e)) return;
			confirmed = false;
			problem = errorReason(e);
		} finally {
			if (!lifetime.signal.aborted) sending = false;
		}
	}
	function close() {
		if (sending) return;
		if (move) switchMode(false);
		else inbox.close();
	}
</script>

{#key move}
	<Dialog
		bind:open={
			() => true,
			(v) => {
				if (!v) close();
			}
		}
		{title}
		icon={MonitorCheck}
		detail={'№ ' + id}
		size="xl"
		dismissible={!sending}
	>
		<div class="content">
			{#if initial && report && receipt}
				{#if waiting || move}
					{#if move && changed && !choice}
						<Callout tone="warning"
							>Исходный заказ изменился. Сверьте обе карточки ещё раз и укажите причину переноса.</Callout
						>
					{/if}
					<Target
						{initial}
						{move}
						{locked}
						bind:choice
						bind:confirmed
						onchanged={() => void reload(null, true)}
					/>
					{#if move}
						<Textarea
							label={t.reason}
							bind:value={reason}
							required
							maxlength={500}
							disabled={sending}
							hint="Причина появится в истории обоих заказов."
						/>
					{:else}
						<Textarea
							label={t.note}
							bind:value={comment}
							maxlength={500}
							minRows={1}
							disabled={sending}
							placeholder="Необязательно"
						/>
					{/if}
					{#if invalid}<Callout tone="warning"
							>Удалите управляющие символы, например табуляцию.</Callout
						>{/if}
				{:else if receipt.order_id !== null}
					<div class="accepted">
						<strong>{t.receivedEarlier(receipt.order_id)}</strong>
						{#if receipt.decided_at}<span
								>{t.decided(receipt.decided_by, formatPrecise(receipt.decided_at))}</span
							>{/if}
						{#if receipt.note}<span>{receipt.note}</span>{/if}
					</div>
				{/if}
				{#if !move}
					{#key destination}<Preview {report} orderId={destination} />{/key}
				{/if}
			{:else if !problem}
				<Spinner />
			{/if}
		</div>
		{#snippet footer()}
			{#if problem}
				<div class="failure">
					<Callout tone="danger"
						>{problem}
						{#snippet actions()}
							<Button size="sm" onclick={() => void reload(choice?.selected?.id ?? null)}
								>{t.reload}</Button
							>
						{/snippet}
					</Callout>
				</div>
			{/if}
			<div class="controls">
				<Button variant="ghost" disabled={sending} onclick={() => (move ? close() : inbox.back())}
					>{move ? ru.common.cancel : 'К списку'}</Button
				>
				{#if waiting}<Button disabled={locked} onclick={() => (reject = true)}>{t.reject}</Button
					>{/if}
				{#if (move || waiting) && choice?.selected}
					<Button
						variant="primary"
						icon={Check}
						disabled={!decision}
						busy={sending}
						onclick={() => void submit(decision)}
					>
						{move ? t.moveTo(choice.selected.id) : t.acceptIn(choice.selected.id)}
					</Button>
				{:else if !move && receipt?.state === 'accepted' && canMove}
					<Button disabled={locked} onclick={() => switchMode(true)}>{t.move}</Button>
				{/if}
			</div>
		{/snippet}
	</Dialog>
{/key}
{#if reject && waiting && receipt}
	{@const version = receipt.version}
	<ConfirmDialog
		bind:open={reject}
		title="Отклонить отчёт № {id}?"
		description="Содержимое удалится из входящих. Для повторной отправки потребуется новая редакция отчёта. Заказ останется без изменений."
		confirmLabel="Отклонить отчёт"
		onconfirm={() => submit({ kind: 'reject', version })}
	/>
{/if}

<style>
	.content {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-4);
		font-size: var(--text-md);
		overflow-wrap: anywhere;
	}
	.controls {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		align-items: center;
		width: 100%;
		gap: var(--space-2);
	}
	.controls :global(button:first-child) {
		margin-right: auto;
	}
	.accepted {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-2) var(--space-3);
		background: var(--success-soft);
		color: var(--success-text);
		border-radius: var(--radius-md);
		white-space: pre-wrap;
	}
	.failure {
		width: 100%;
		overflow-wrap: anywhere;
	}
	:global([data-width='xs']) .content {
		padding: var(--space-3);
	}
	:global([data-width='xs']) .controls :global(button.primary) {
		width: 100%;
	}
</style>
