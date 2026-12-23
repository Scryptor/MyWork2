<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import type { DiagnosticCandidate } from '$api/DiagnosticCandidate';
	import type { DiagnosticTarget } from '$api/DiagnosticTarget';
	import { diagnosticTarget } from '#lib/api/diagnostics.js';
	import { errorReason } from '#lib/api/client.js';
	import { ru } from '#lib/i18n/ru.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import { orderNumber, warnings } from './review.js';
	import { destination, serialLabel } from './format.js';
	import { lostAccess } from './inbox.svelte.js';

	let {
		initial,
		move,
		locked,
		choice = $bindable(),
		confirmed = $bindable(),
		onchanged
	}: {
		initial: DiagnosticTarget;
		move: boolean;
		locked: boolean;
		choice: DiagnosticTarget | null;
		confirmed: boolean;
		onchanged: () => void;
	} = $props();
	const t = ru.pcDiagnostics;
	const origin = $derived(initial.receipt);
	const selected = $derived(choice?.selected);
	const matches = $derived(choice?.matches ?? initial.matches);
	const more = $derived(choice?.more_matches ?? initial.more_matches);
	let text = $state(untrack(() => String(choice?.selected?.id ?? '')));
	let problem = $state('');
	let lookup = $state.raw<AbortController | null>(null);
	onDestroy(() => lookup?.abort());

	function clear() {
		lookup?.abort();
		lookup = null;
		confirmed = false;
		choice = null;
		problem = '';
	}
	async function verify(id = orderNumber(text)) {
		if (locked) return;
		clear();
		if (!id) {
			problem = 'Введите положительный номер заказа.';
			return;
		}
		if (move && id === initial.current_order?.id) {
			problem = 'Выберите другой заказ.';
			return;
		}
		text = String(id);
		const controller = (lookup = new AbortController());
		const { signal } = controller;
		try {
			const next = await diagnosticTarget(origin.id, id, signal);
			if (signal.aborted) return;
			if (next.receipt.version !== origin.version || next.receipt.state !== origin.state) {
				onchanged();
				return;
			}
			if (next.selected?.id === id) choice = next;
			else problem = t.noMatch;
		} catch (e) {
			if (!signal.aborted && !lostAccess(e)) problem = errorReason(e);
		} finally {
			if (!signal.aborted) lookup = null;
		}
	}
	const model = (row: DiagnosticCandidate) =>
		[row.device_type, row.brand, row.model || t.modelMissing].filter(Boolean).join(' ');
</script>

<div class="target">
	{#if move && initial.current_order}
		{@const from = initial.current_order}
		<div><strong>{t.fromOrder(from.id)}</strong> · {model(from)} · {serialLabel(from.serial)}</div>
	{/if}
	<div class="select">
		<TextInput
			label={t.orderNumber}
			inputmode="numeric"
			bind:value={text}
			disabled={locked}
			oninput={clear}
			onenter={() => void verify()}
		/>
		<Button onclick={() => void verify()} busy={!!lookup} disabled={locked || !text.trim()}
			>{t.verify}</Button
		>
	</div>
	{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
	{#if !move && matches.length > 1}
		<div class="matches">
			<strong>По штрихкоду найдено несколько заказов</strong>
			{#each matches as match (match.id)}
				<button
					type="button"
					aria-label="Выбрать заказ № {match.id} · {model(match)} · {serialLabel(match.serial)}"
					disabled={locked}
					onclick={() => void verify(match.id)}
				>
					<b>№ {match.id}</b>
					{model(match)} · {serialLabel(match.serial)}
				</button>
			{/each}
			{#if more}<span>Показаны первые совпадения. Остальные заказы можно найти по номеру.</span
				>{/if}
		</div>
	{/if}
	<div class="pair">
		<div>
			<span>В отчёте · {destination(origin.summary?.order ?? null)}</span>
			<strong>{origin.summary?.model || t.modelMissing}</strong>
			<span>{serialLabel(origin.summary?.serial)}</span>
			{#if destination(origin.target) !== destination(origin.summary?.order ?? null)}
				<span>При отправке · {destination(origin.target)}</span>
			{/if}
		</div>
		<div>
			{#if selected}
				<span>{move ? 'В заказ № ' + selected.id : t.order(selected.id)}</span>
				<strong>{model(selected)}</strong>
				<span>{serialLabel(selected.serial)}</span>
			{:else}
				<strong>{lookup ? 'Сверяю заказ…' : move ? 'Выберите новый заказ' : t.noMatch}</strong>
				{#if !lookup}<span>Введите номер заказа и нажмите «Сверить».</span>{/if}
			{/if}
		</div>
	</div>
	{#if choice?.warnings.length && selected}
		<Callout tone="warning" title="Проверьте перед подтверждением">
			{#each choice.warnings as key (key)}
				<div>
					{warnings[key]}{key === 'older_revision'
						? ' ' + t.older(choice.latest_revision) + '.'
						: ''}
				</div>
			{/each}
		</Callout>
		<Checkbox label={t.checked} bind:checked={confirmed} disabled={locked} />
	{/if}
</div>

<style>
	.target {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.select {
		display: grid;
		grid-template-columns: minmax(0, 14rem) auto;
		align-items: end;
		justify-content: start;
		gap: var(--space-2);
	}
	.pair {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(15rem, 100%), 1fr));
		gap: var(--space-3);
		padding: var(--space-3);
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}
	.pair > div,
	.matches {
		display: grid;
		gap: var(--space-1);
		align-content: start;
	}
	.pair span {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.pair strong {
		font-size: var(--text-lg);
	}
	.matches button {
		padding: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface);
		text-align: left;
		color: var(--text);
		font: inherit;
		cursor: pointer;
	}
	.matches button:hover {
		background: var(--accent-soft);
	}
</style>
