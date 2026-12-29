<script lang="ts">
	import { untrack } from 'svelte';
	import type { LabelSpec } from '$api/LabelSpec';
	import type { LabelTemplate } from '$api/LabelTemplate';
	import type { LabelProfile } from '$api/LabelProfile';
	import { ApiError } from '#lib/api/client.js';
	import { labelTemplates, saveLabelTemplate } from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { failure } from './printers.svelte.js';
	import { rollDetails } from './rolls.js';
	let {
		spec,
		profile,
		original,
		manage,
		onclose,
		onsave,
		onopen
	}: {
		spec: LabelSpec;
		profile: LabelProfile;
		original: LabelTemplate | null;
		manage: boolean;
		onclose: () => void;
		onsave: (v: LabelTemplate) => void;
		onopen: (v: LabelTemplate) => void;
	} = $props();
	const same = sessionGuard();
	let open = $state(true);
	let name = $state(untrack(() => original?.name ?? ''));
	let shared = $state(untrack(() => !!original?.shared && manage));
	let copy = $state(untrack(() => !original || (original.shared && !manage)));
	let error = $state(''),
		busy = $state(false),
		conflict = $state(false);
	const update = $derived(original && !copy && original.shared === shared ? original : null);
	async function save() {
		if (busy || !same() || !name.trim()) return;
		busy = true;
		error = '';
		conflict = false;
		try {
			const result = await saveLabelTemplate({
				id: update?.id ?? null,
				version: update?.version ?? 0,
				name,
				shared,
				spec,
				profile
			});
			if (same()) onsave(result);
		} catch (e) {
			error = failure(e);
			conflict = e instanceof ApiError && e.code === 'conflict' && !!update;
		} finally {
			busy = false;
		}
	}
	async function latest() {
		if (!original || !same()) return;
		busy = true;
		try {
			const found = (await labelTemplates()).find((x) => x.id === original?.id);
			if (found && same()) onopen(found);
			else error = 'Макет удалён. Сохраните свою копию.';
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog
	bind:open
	title={update ? 'Сохранить изменения' : 'Сохранить шаблон'}
	{onclose}
	dismissible={!busy}
>
	<form
		class="fields"
		onsubmit={(e) => {
			e.preventDefault();
			void save();
		}}
	>
		<TextInput
			label="Название шаблона"
			bind:value={name}
			maxlength={120}
			hint={rollDetails(profile)}
		/>
		{#if original && (!original.shared || manage)}<Checkbox
				label="Сохранить отдельную копию"
				bind:checked={copy}
			/>{/if}
		{#if manage}<Checkbox
				label="Общий шаблон"
				hint="Макет и его изображения будут доступны сотрудникам с правом на этикетки."
				bind:checked={shared}
			/>{/if}
		{#if error}<Callout tone="warning">{error}</Callout>{/if}
		{#if conflict}
			<div class="buttons">
				<Button disabled={busy} onclick={() => void latest()}>Открыть актуальный вариант</Button>
				<Button
					onclick={() => {
						copy = true;
						name += ' (копия)';
						conflict = false;
						error = '';
					}}>Сохранить под другим именем</Button
				>
			</div>
		{/if}
		<div class="buttons">
			<Button onclick={onclose} disabled={busy}>Отмена</Button>
			<Button type="submit" variant="primary" disabled={!name.trim() || conflict} {busy}
				>{update ? 'Обновить шаблон' : 'Сохранить'}</Button
			>
		</div>
	</form>
</Dialog>

<style>
	.fields {
		display: grid;
		gap: var(--space-3);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
