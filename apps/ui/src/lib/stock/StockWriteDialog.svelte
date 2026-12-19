<!-- Общее подтверждение в карточке и отчёте. После обрыва повторяется именно исходная команда. -->
<script lang="ts">
	import { type Component, type Snippet } from 'svelte';
	import type { StockBalanceUpdate } from '$api/StockBalanceUpdate';
	import type { StockOperationCommand } from '$api/StockOperationCommand';
	import { currentSessionToken, errorReason } from '#lib/api/client.js';
	import { getToken, sessionUserId } from '#lib/api/session.js';
	import { postStockOperation, saveStockBalance } from '#lib/api/stock.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { sessionEpoch } from '#lib/app/session-reset.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { newDraftKey } from '#lib/intake/draft.js';
	import { uncertainWrite } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import type { StockEditor } from './editor.svelte.js';

	let {
		open = $bindable(true),
		itemId,
		editor,
		title,
		icon,
		label,
		allowed,
		danger = false,
		children,
		command,
		ondone,
		onconflict,
		oncheck
	}: {
		open: boolean;
		itemId: number;
		editor?: StockEditor;
		title: string;
		icon: Component;
		label: string;
		allowed: boolean;
		danger?: boolean;
		children: Snippet<[boolean]>;
		command: () => Omit<StockOperationCommand, 'request_key'> | StockBalanceUpdate;
		ondone: () => void;
		onconflict: () => string;
		oncheck: () => void;
	} = $props();

	let busy = $state(false);
	let problem = $state('');
	let uncertain = $state.raw<StockOperationCommand | null>(null);
	const locked = $derived(busy || !!uncertain);
	const epoch = sessionEpoch();
	const token = getToken();
	const author = sessionUserId();

	// Повторный вход того же сотрудника в соседней вкладке меняет токен.
	// Другая учётная запись и новый сеанс после выхода не наследуют эту команду.
	function active() {
		if (!open) return false;
		if (sessionEpoch() === epoch) {
			try {
				const current = currentSessionToken();
				if (current === token || (author !== null && sessionUserId() === author)) return true;
			} catch {
				// При смене пользователя клиент уже завершает старый сеанс.
			}
		}
		open = false;
		return false;
	}
	$effect(() => {
		if (open) return submitShortcut(() => void submit());
	});

	async function submit() {
		if (busy || (!allowed && !uncertain) || !active()) return;
		const draft = command();
		const body =
			uncertain ?? ('operation' in draft ? { ...draft, request_key: newDraftKey() } : draft);
		const write = () => {
			if (!active()) throw new Error(ru.auth.sessionChanged);
			return 'operation' in body
				? postStockOperation(itemId, body)
				: saveStockBalance(itemId, body);
		};
		problem = '';
		busy = true;
		try {
			if (editor) await editor.run(write, { expectedVersion: body.version });
			else await write();
		} catch (e) {
			if (!active()) return;
			if ('operation' in body && (uncertain || uncertainWrite(e))) {
				if (uncertain) problem = errorReason(e);
				uncertain = body;
			} else {
				problem = isConflict(e) ? onconflict() : errorReason(e);
			}
			return;
		} finally {
			busy = false;
		}
		if (active()) {
			ondone();
			open = false;
		}
	}

	function close() {
		if (busy || !active()) return;
		if (uncertain) oncheck();
		open = false;
	}
</script>

<Dialog bind:open {title} {icon} dismissible={!locked}>
	<div class="form">
		{@render children(locked)}
		{#if uncertain}
			<Callout tone="warning"
				>Ответ сервера не получен. Повторите запрос без риска дубликата или закройте окно и сверьте
				историю позиции.</Callout
			>
		{/if}
		{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
	</div>
	{#snippet footer()}
		<Button disabled={busy} onclick={close}>{uncertain ? 'Закрыть' : ru.common.cancel}</Button>
		<Button
			variant={danger ? 'danger' : 'primary'}
			{busy}
			disabled={busy || (!allowed && !uncertain)}
			onclick={() => void submit()}
		>
			{uncertain ? 'Повторить' : label}
		</Button>
	{/snippet}
</Dialog>

<style>
	.form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
</style>
