<script lang="ts">
	import type { Checklist } from '$api/Checklist';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { commentLimit, pendingItems, skipPreview } from './inspection.js';

	let {
		sheet,
		stage,
		onclose,
		onconfirm
	}: {
		sheet: Checklist;
		stage: string;
		onclose: () => void;
		onconfirm: (reason: string) => void;
	} = $props();

	const name = $props.id();
	const custom = 'Своя причина';
	const choices = [
		'Устройство не включается',
		'Не удалось разблокировать устройство',
		'Клиент попросил не проверять',
		custom
	];
	const items = $derived(pendingItems(sheet));
	let choice = $state('');
	let text = $state('');
	const reason = $derived(choice === custom ? text.trim() : choice);
	const preview = $derived(skipPreview(sheet.note, reason));
	const excess = $derived(preview.length - commentLimit);
	const valid = $derived(reason !== '' && excess <= 0 && items.length > 0);

	function confirm() {
		if (valid) onconfirm(reason);
	}
	$effect(() => submitShortcut(confirm));
</script>

<Dialog open title="Причина пропуска" {onclose}>
	<div class="content">
		<div>
			<strong>{stage} · Без отметки {items.length}</strong>
			<p>В этих строках появится «Пропущено». Остальные отметки сохранятся.</p>
		</div>
		<!-- svelte-ignore a11y_no_noninteractive_tabindex (длинный список прокручивается с клавиатуры) -->
		<ul aria-label="Проверки без отметки" tabindex="0">
			{#each items as item (item.key)}
				<li><span>{item.group}</span> {item.label}</li>
			{/each}
		</ul>
		<fieldset>
			<legend>Почему пропускаете?</legend>
			{#each choices as option (option)}
				<label class:selected={choice === option}>
					<input type="radio" {name} value={option} bind:group={choice} />
					{option}
				</label>
			{/each}
			{#if choice === custom}
				<TextInput ariaLabel={custom} bind:value={text} placeholder="Укажите причину" />
			{/if}
		</fieldset>
		<div>
			<div class="caption">
				<strong>Комментарий для клиента</strong>
				<span class:over={excess > 0}>{preview.length} / {commentLimit}</span>
			</div>
			{#if excess > 0}
				<p role="alert">
					Сократите причину или комментарий в разделе «Итоги» на {countLabel(excess, [
						'знак',
						'знака',
						'знаков'
					])}.
				</p>
			{/if}
			{#if preview.comment}
				<section aria-label="Комментарий для клиента">{preview.comment}</section>
			{:else}
				<p>Выберите причину, чтобы увидеть запись для клиента.</p>
			{/if}
		</div>
	</div>
	{#snippet footer()}
		<Button onclick={onclose}>{ru.common.cancel}</Button>
		<Button variant="primary" disabled={!valid} onclick={confirm}>Пропустить</Button>
	{/snippet}
</Dialog>

<style>
	.content {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	p {
		margin: var(--space-1) 0 0;
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		font-size: var(--text-sm);
		max-height: min(20dvh, calc(var(--space-12) * 3));
		overflow-y: auto;
		border-block: 1px solid var(--border);
	}
	li {
		display: grid;
		grid-template-columns: 2fr 3fr;
		gap: var(--space-2);
		padding: var(--space-1) 0;
	}
	li span,
	.caption span {
		color: var(--text-3);
	}
	fieldset {
		min-width: 0;
		border: 0;
		margin: 0;
		padding: 0;
	}
	legend {
		padding: 0;
		font-weight: 600;
		margin-bottom: var(--space-1);
	}
	label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		border-radius: var(--radius-sm);
		padding: var(--space-1) var(--space-2);
		min-height: var(--control-lg);
		cursor: pointer;
	}
	input {
		accent-color: var(--accent);
		flex: none;
		margin: 0;
		cursor: inherit;
	}
	label:hover {
		background: var(--surface-2);
	}
	label.selected {
		color: var(--accent-text);
		background: var(--accent-soft);
	}
	.caption {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-1);
		flex-wrap: wrap;
	}
	.caption span {
		font-variant-numeric: tabular-nums;
		font-size: var(--text-sm);
	}
	.caption .over,
	[role='alert'] {
		color: var(--danger-text);
	}
	section {
		white-space: pre-wrap;
		margin-top: var(--space-2);
		border-left: 2px solid var(--accent);
		padding-left: var(--space-2);
	}
</style>
