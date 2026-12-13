<script module lang="ts">
	import type { StockCategory } from '$api/StockCategory';

	export type CategoryEdit =
		| { mode: 'create'; parent: number | null }
		| { mode: 'rename' | 'move'; category: StockCategory };
</script>

<script lang="ts">
	import { untrack } from 'svelte';
	import type { StockCategoryPatch } from '$api/StockCategoryPatch';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { createStockCategory, updateStockCategory } from '#lib/api/stock.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import StockCategoryPicker from './StockCategoryPicker.svelte';
	import { categoryText as t } from './category-text.js';

	let {
		edit,
		categories,
		onsaved,
		onclose
	}: {
		edit: CategoryEdit;
		categories: StockCategory[];
		onsaved: (category: StockCategory) => void;
		onclose: () => void;
	} = $props();

	// Снимок исходных полей и версии нужен даже при фоновом обновлении дерева.
	const original = untrack(() => (edit.mode === 'create' ? undefined : edit.category));
	let name = $state(original?.name ?? '');
	let parent = $state(
		untrack(() => (edit.mode === 'create' ? edit.parent : edit.category.parent_id))
	);
	let busy = $state(false);
	let problem = $state<string>();
	let nameError = $state<string>();
	let parentError = $state<string>();
	const title = $derived(
		edit.mode === 'create' ? t.createTitle : edit.mode === 'move' ? t.moveTitle : t.editTitle
	);
	$effect(() => submitShortcut(() => void submit()));

	async function submit() {
		if (busy) return;
		problem = undefined;
		nameError = undefined;
		parentError = undefined;
		const text = name.trim();
		if (!text) {
			nameError = t.nameRequired;
			return;
		}
		const patch: StockCategoryPatch = {};
		if (original && original.name !== text) patch.name = text;
		if (original && original.parent_id !== parent) patch.parent_id = parent;
		if (original && Object.keys(patch).length === 0) {
			onclose();
			return;
		}
		busy = true;
		try {
			const saved = original
				? await updateStockCategory(original.id, original.version, patch)
				: await createStockCategory({ name: text, parent_id: parent });
			onsaved(saved);
		} catch (e) {
			const bad = e instanceof ApiError ? e.body?.fields[0] : undefined;
			if (bad?.field === 'name') nameError = bad.code === 'duplicate' ? t.duplicate : bad.message;
			else if (bad?.field === 'parent_id')
				parentError = bad.code === 'cycle' ? t.invalidMove : t.parentMissing;
			else problem = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog open {title} dismissible={!busy} {onclose}>
	<form
		onsubmit={(e) => {
			e.preventDefault();
			void submit();
		}}
	>
		<TextInput
			label={t.name}
			maxlength={100}
			autocomplete="off"
			disabled={busy || edit.mode === 'move'}
			error={nameError}
			bind:value={name}
		/>
		{#if edit.mode !== 'rename'}
			<StockCategoryPicker
				{categories}
				parent
				exclude={original?.id}
				readonly={busy}
				error={parentError}
				bind:value={parent}
			/>
		{/if}
		{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
		<div class="buttons">
			<Button disabled={busy} onclick={onclose}>{ru.common.cancel}</Button>
			<Button type="submit" variant="primary" {busy}
				>{edit.mode === 'create' ? t.create : t.save}</Button
			>
		</div>
	</form>
</Dialog>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.buttons {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
