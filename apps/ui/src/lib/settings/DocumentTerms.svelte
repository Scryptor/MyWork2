<script lang="ts">
	import FileText from '@lucide/svelte/icons/file-text';
	import { tick } from 'svelte';
	import type { DocumentTermsInfo } from '$api/DocumentTermsInfo';
	import type { TermsGroup } from '$api/TermsGroup';
	import { ru } from '#lib/i18n/ru.js';
	import { documentName } from '#lib/print/print.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { createDocumentTerms } from './document-terms.svelte.js';
	import type { SettingsEditor } from './settings-editor.svelte.js';
	import TermsActions from './TermsActions.svelte';

	let {
		group,
		editor,
		info
	}: { group: TermsGroup; editor: SettingsEditor; info: DocumentTermsInfo | null | undefined } =
		$props();
	const t = ru.settings;
	const label = $derived(group === 'intake' ? t.intakeTerms : t.issueTerms);
	const help = $derived(
		group === 'intake' ? ru.help.documents.intakeTerms : ru.help.documents.issueTerms
	);
	const terms = $derived(editor.terms[group]);
	const locked = $derived(!editor.canEdit || !info);
	const kinds = $derived(
		info?.[`${group}_kinds`].map((kind) => `«${documentName(kind)}»`).join(', ')
	);
	let expanded = $state(false);
	let input = $state<HTMLTextAreaElement | null>(null);
	let draft = $state.raw<ReturnType<typeof createDocumentTerms> | null>(null);

	$effect(() => {
		// После смены прав или сервера пользователь должен заново увидеть типовой текст.
		if (locked) draft = null;
	});

	function toggle(open: boolean) {
		// В WebKit сворачивание мышью может удалить поле до события blur.
		if (!open && terms.pending && !terms.error) void editor.flush({ retryFailed: false });
		expanded = open;
	}

	async function compare() {
		expanded = true;
		await tick();
		input?.focus();
	}
	function restore() {
		if (locked || !info || terms.pending) return;
		draft = createDocumentTerms(group, { text: terms.text, formatted: terms.formatted }, terms);
		draft.preview(info.standard);
	}
</script>

<Disclosure icon={FileText} title={label} bind:expanded={() => expanded, toggle}>
	{#if expanded}
		{#if info}
			<p>{kinds ? t.termsUsage(kinds) : t.noTermsUsage}</p>
			{#if info.has_custom_code}<p>{t.termsCustomCode}</p>{/if}
		{/if}
		<Textarea
			bind:ref={input}
			{label}
			{help}
			minRows={5}
			maxRows={12}
			readonly={locked}
			error={editor.fieldError(`${group}_terms`)}
			bind:value={() => terms.text, (v) => terms.edit(v)}
			onblur={() => void editor.flush({ retryFailed: false })}
		/>
		<TermsActions {terms} {label} {locked} />
		{#if !locked && !terms.conflict}
			<div>
				<Button size="sm" disabled={terms.pending} onclick={restore}>{t.restoreTerms}</Button>
			</div>
		{/if}
	{/if}
</Disclosure>
{#if terms.conflict && !expanded}
	<div class="conflict" role="alert">
		<span>{t.termsConflict(label)}</span>
		<Button size="sm" onclick={compare}>{t.compareTerms}</Button>
	</div>
{/if}
{#if draft && !locked}
	<ConfirmDialog
		bind:open={
			() => !!draft,
			(open) => {
				if (!open) {
					draft?.cancel();
					draft = null;
				}
			}
		}
		title={t.restoreTitle(label)}
		description={t.restoreRates}
		confirmLabel={t.restoreConfirm}
		onconfirm={async () => {
			if (!locked) await draft?.save();
		}}
	>
		{#snippet details()}
			{#if draft}
				<Textarea
					readonly
					label={t.standardTerms}
					value={draft.value.text}
					hint={draft.value.formatted ? t.termsNumbered : t.termsPlain}
					minRows={5}
					maxRows={12}
				/>
			{/if}
		{/snippet}
	</ConfirmDialog>
{/if}

<style>
	p {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.conflict {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		padding: 0 var(--space-3) var(--space-3);
		color: var(--danger-text);
	}
</style>
