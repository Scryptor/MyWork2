<script lang="ts">
	import { untrack } from 'svelte';
	import type { Assignment } from '$api/Assignment';
	import type { AssignmentPerson } from '$api/AssignmentPerson';
	import { assignmentEmployees, createAssignment } from '#lib/api/assignments.js';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import DateTimeInput from '#lib/ui/DateTimeInput.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	let {
		open = $bindable(false),
		example = null,
		oncreated
	}: {
		open: boolean;
		example?: Assignment | null;
		oncreated: (assignment: Assignment) => void;
	} = $props();
	let title = $state('');
	let wholeTeam = $state(false);
	let chosen = $state<number[]>([]);
	let deadline = $state<string | null>(null);
	let invalidDeadline = $state(false);
	let today = $state<string>();
	let urgent = $state(false);
	let steps = $state('');
	let note = $state('');
	let busy = $state(false);
	let problem = $state('');
	let employees = $state.raw<AssignmentPerson[] | null>(null);
	let employeeError = $state('');
	let reload = $state(0);
	let form = $state<HTMLFormElement | null>(null);

	$effect(() => {
		if (!open) return;
		return serverClock.watchDay(app.settings.timezone, (day) => (today = day));
	});

	$effect(() => {
		if (!open) return;
		void reload;
		const controller = new AbortController();
		employees = null;
		employeeError = '';
		assignmentEmployees(controller.signal).then(
			(result) => {
				if (!controller.signal.aborted) employees = result;
			},
			(e) => {
				if (!controller.signal.aborted) employeeError = errorReason(e);
			}
		);
		return () => controller.abort();
	});
	$effect(() => {
		if (!open) return;
		untrack(() => {
			title = example?.title ?? '';
			steps = example?.steps.map((step) => step.title).join('\n') ?? '';
			note = example?.note ?? '';
			urgent = example?.urgent ?? false;
			problem = '';
			deadline = null;
			invalidDeadline = false;
			wholeTeam = false;
			chosen = [];
		});
		return submitShortcut(() => form?.requestSubmit());
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		problem = '';
		if (!title.trim()) {
			problem = 'Введите название поручения';
			return;
		}
		if (!wholeTeam && !chosen.length) {
			problem = 'Выберите исполнителей или всю смену';
			return;
		}
		if (invalidDeadline) {
			problem = 'Проверьте дату и время крайнего срока';
			return;
		}
		busy = true;
		try {
			const assignment = await createAssignment({
				title: title.trim(),
				whole_team: wholeTeam,
				assignee_ids: wholeTeam ? [] : chosen,
				due_at: deadline ? deadline + ':00' : null,
				urgent,
				note: note.trim(),
				steps: steps
					.split('\n')
					.map((s) => s.trim())
					.filter(Boolean)
			});
			oncreated(assignment);
			open = false;
		} catch (e) {
			problem = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="Дать поручение" dismissible={!busy}>
	<form bind:this={form} onsubmit={submit} class="form">
		<TextInput label="Название" bind:value={title} autofocus />
		<fieldset class="people">
			<legend>Исполнители</legend>
			<Checkbox label="Вся смена" bind:checked={wholeTeam} />
			{#if !wholeTeam}
				{#if employeeError}
					<div role="alert">
						{employeeError}
						<Button size="sm" onclick={() => reload++}>{ru.common.retry}</Button>
					</div>
				{:else if employees === null}
					<span class="hint">Загружаем сотрудников…</span>
				{:else if !employees.length}
					<span class="hint">Список сотрудников пуст. Можно дать поручение всей смене.</span>
				{:else}
					<div class="choices">
						{#each employees as person (person.id)}
							<Checkbox
								label={person.name}
								bind:checked={
									() => chosen.includes(person.id),
									(checked) => {
										chosen = checked
											? [...chosen, person.id]
											: chosen.filter((id) => id !== person.id);
									}
								}
							/>
						{/each}
					</div>
				{/if}
			{/if}
		</fieldset>
		<div class="schedule">
			{#if open}
				<DateTimeInput
					label="Крайний срок"
					{today}
					bind:value={deadline}
					bind:invalid={invalidDeadline}
				/>
			{/if}
			<Checkbox label="Срочно" bind:checked={urgent} />
		</div>
		<Textarea label="Шаги" hint="Каждый шаг с новой строки" bind:value={steps} />
		<Textarea label="Заметка" bind:value={note} />
		{#if problem}<p class="problem" role="alert">{problem}</p>{/if}
		<div class="actions">
			<Button onclick={() => (open = false)} disabled={busy}>{ru.common.cancel}</Button>
			<Button type="submit" variant="primary" {busy}>Дать поручение</Button>
		</div>
	</form>
</Dialog>

<style>
	.form,
	.people {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
	}
	.people {
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		margin: 0;
		padding: var(--space-3);
	}
	legend {
		padding: 0 var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.choices {
		display: grid;
		max-height: calc(var(--control-lg) * 4);
		overflow: auto;
		gap: var(--space-1);
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.hint {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.schedule,
	.actions {
		display: flex;
		align-items: end;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.actions {
		justify-content: flex-end;
	}
	.problem {
		color: var(--danger-text);
		margin: 0;
	}
</style>
