<script lang="ts">
	import { untrack } from 'svelte';
	import type { AssignmentNotice } from '$api/AssignmentNotice';
	import { getAssignmentNotice, saveAssignmentNotice } from '#lib/api/assignments.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	let {
		open = $bindable(false),
		notice,
		onsaved
	}: {
		open: boolean;
		notice: AssignmentNotice;
		onsaved: (value: AssignmentNotice) => void;
	} = $props();
	let draft = $state('');
	let version = $state(0);
	let busy = $state(false);
	let problem = $state('');
	let latest = $state.raw<AssignmentNotice | null>(null);
	let form = $state<HTMLFormElement | null>(null);

	$effect(() => {
		if (!open) return;
		untrack(() => {
			draft = notice.text;
			version = notice.version;
			latest = null;
			problem = '';
		});
		return submitShortcut(() => form?.requestSubmit());
	});
	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (busy || latest) return;
		busy = true;
		problem = '';
		try {
			onsaved(await saveAssignmentNotice({ text: draft.trim(), version }));
			open = false;
		} catch (e) {
			if (e instanceof ApiError && e.code === 'conflict') {
				try {
					latest = await getAssignmentNotice();
				} catch (failed) {
					problem = errorReason(failed);
				}
			} else problem = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="Объявление для смены" dismissible={!busy}>
	<form bind:this={form} onsubmit={save}>
		<Textarea
			label="Текст объявления"
			hint="Чтобы снять объявление, очистите текст и сохраните."
			bind:value={draft}
		/>
		{#if latest}
			<div role="alert">
				<p>Другой сотрудник изменил объявление.</p>
				<p>{latest.text || 'Объявление снято'}</p>
				<Button
					size="sm"
					onclick={() => {
						draft = latest!.text;
						version = latest!.version;
						latest = null;
					}}>Взять новый текст</Button
				>
				<Button
					size="sm"
					onclick={() => {
						version = latest!.version;
						latest = null;
					}}>Оставить мой текст</Button
				>
			</div>
		{/if}
		{#if problem}<p role="alert">{problem}</p>{/if}
		<div class="actions">
			<Button onclick={() => (open = false)} disabled={busy}>{ru.common.cancel}</Button>
			<Button type="submit" variant="primary" {busy} disabled={!!latest}>Сохранить</Button>
		</div>
	</form>
</Dialog>

<style>
	form {
		display: grid;
		gap: var(--space-3);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	p[role='alert'] {
		color: var(--danger-text);
	}
</style>
