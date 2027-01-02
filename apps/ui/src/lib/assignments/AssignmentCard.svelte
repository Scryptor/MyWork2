<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import X from '@lucide/svelte/icons/x';
	import type { Assignment } from '$api/Assignment';
	import { getAssignment, markAssignment, markAssignmentStep } from '#lib/api/assignments.js';
	import { errorReason } from '#lib/api/client.js';
	import { createEntityEditor } from '#lib/app/entity-editor.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatFull } from '#lib/format/date.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';
	import { assignedTo } from './view.js';

	let {
		item,
		onchanged,
		onclose
	}: { item: Assignment; onchanged: (record: Assignment) => void; onclose: () => void } = $props();
	const initial = untrack(() => item);
	const editor = createEntityEditor<Assignment, 'done'>({
		initial,
		fields: ['done'],
		load: () => getAssignment(initial.id),
		save: (patch) => markAssignment(initial.id, patch.done!),
		emit: (updated) => onchanged(updated)
	});
	$effect(() => editor.receive(item));
	onDestroy(() => editor.dispose());
	const record = $derived(editor.record.version > item.version ? editor.record : item);
	const count = $derived(record.steps.filter((s) => s.done).length);
	let pending = $state<{ index: number | null; done: boolean } | null>(null);
	let error = $state('');
	let stepsHeading = $state<HTMLHeadingElement>();
	export function focusSteps(id: number) {
		if (record.id === id) stepsHeading?.focus();
	}

	async function mark(index: number | null, done: boolean) {
		if (pending || !record.can_complete) return;
		pending = { index, done };
		error = '';
		try {
			if (index === null) {
				editor.autosave.commit('done', done);
				if (!(await editor.flush())) {
					error = editor.lost ?? errorReason(editor.autosave.error);
					editor.drop();
				}
			} else {
				await editor.run(() => markAssignmentStep(record.id, index, done));
			}
		} catch (e) {
			error = errorReason(e);
		} finally {
			pending = null;
		}
	}
</script>

<section class="card" aria-label="Карточка поручения">
	<header>
		{#if display.narrow}<IconButton
				icon={ArrowLeft}
				label="К списку поручений"
				onclick={onclose}
			/>{/if}
		<h2>{record.title}</h2>
		{#if !display.narrow}<IconButton
				icon={X}
				label="Закрыть карточку поручения"
				onclick={onclose}
			/>{/if}
	</header>
	<dl>
		<dt>Поручил</dt>
		<dd>{record.author_name}</dd>
		<dt>Исполнители</dt>
		<dd>{assignedTo(record)}</dd>
		<dt>Крайний срок</dt>
		<dd class:late={record.overdue}>
			{record.due_at ? formatFull(record.due_at) : 'Без срока'}
			{#if record.overdue}<Badge tone="danger">Просрочено</Badge>{/if}
		</dd>
		{#if record.urgent}<dt>Приоритет</dt>
			<dd><Badge tone="warning">Срочно</Badge></dd>{/if}
	</dl>
	<div class="execution">
		{#if record.steps.length}
			<div class="progress">
				<h3 tabindex="-1" bind:this={stepsHeading}>Шаги</h3>
				<span aria-live="polite">{count} из {record.steps.length}</span>
			</div>
			<ProgressBar label="Выполнение поручения" value={count} max={record.steps.length} />
			<ul>
				{#each record.steps as step, index (index)}
					<li class:done={step.done}>
						<Checkbox
							label={step.title}
							bind:checked={
								() => (pending?.index === index ? pending.done : step.done),
								(value) => void mark(index, value)
							}
							disabled={!!pending || !record.can_complete}
						/>
					</li>
				{/each}
			</ul>
		{:else}
			<Checkbox
				label="Выполнено"
				bind:checked={
					() => (pending?.index === null ? pending.done : record.done),
					(value) => void mark(null, value)
				}
				disabled={!!pending || !record.can_complete}
			/>
		{/if}
		{#if error}<p role="alert" class="late">{error}</p>{/if}
	</div>
	{#if record.note}<p class="note">{record.note}</p>{/if}
</section>

<style>
	.card {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
		align-self: start;
		padding: var(--space-4);
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		overflow-wrap: anywhere;
	}
	header,
	.progress {
		display: flex;
		gap: var(--space-2);
		align-items: flex-start;
		justify-content: space-between;
	}
	h2,
	h3,
	p {
		margin: 0;
	}
	h2 {
		flex: 1;
		font-size: var(--text-xl);
		line-height: var(--leading-tight);
	}
	h3 {
		font-size: var(--text-lg);
	}
	dl {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--space-2) var(--space-4);
		margin: 0;
	}
	dt,
	.progress span {
		color: var(--text-3);
	}
	dd {
		margin: 0;
	}
	.late {
		color: var(--danger-text);
	}
	.execution,
	.note {
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
	}
	.execution,
	ul {
		display: grid;
		gap: var(--space-2);
	}
	ul {
		padding: 0;
		margin: var(--space-1) 0 0;
		list-style: none;
	}
	.done :global(.text) {
		text-decoration: line-through;
		color: var(--text-3);
	}
	.note {
		white-space: pre-wrap;
		color: var(--text-2);
	}
</style>
