<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import type { SheetDraft } from './sheet-draft.svelte.js';
	import type { DocumentTermsInfo } from '$api/DocumentTermsInfo';
	import { documentName } from '#lib/print/print.svelte.js';
	import TemplatePreview from './TemplatePreview.svelte';

	let {
		draft,
		orderId,
		canEdit,
		info
	}: {
		info: DocumentTermsInfo | null;
		draft: SheetDraft;
		orderId: number | null;
		canEdit: boolean;
	} = $props();
	const t = ru.templates;
	let comparing = $state(false);
	const conflict = $derived(draft.conflict);
	const group = $derived(draft.terms?.group);
	const kinds = $derived(
		group && info?.[`${group}_kinds`].map((kind) => `«${documentName(kind)}»`).join(', ')
	);
</script>

{#if draft.active || draft.starting}
	<div class="confirmation">
		<strong>{draft.mode === 'file' ? t.filePreview : t.sheetDraft}</strong>
		{#if group}
			<strong>{group === 'intake' ? ru.settings.intakeTerms : ru.settings.issueTerms}</strong>
		{/if}
		<Button
			size="sm"
			icon={Check}
			variant="primary"
			disabled={!draft.canConfirm}
			busy={draft.saving}
			onclick={() => void draft.confirm()}>{t.sheetSave}</Button
		>
		<Button
			size="sm"
			aria-label={t.sheetCancel}
			shortcut="Escape"
			disabled={draft.saving}
			onclick={draft.cancel}>{t.sheetCancel}</Button
		>
		{#if group && info}
			<span>{kinds ? ru.settings.termsUsage(kinds) : ru.settings.noTermsUsage}</span>
			{#if info.has_custom_code}<span>{ru.settings.termsCustomCode}</span>{/if}
		{/if}
		{#if conflict}
			<span role="alert"
				>{conflict.mode === 'template' ? t.conflictTitle : ru.settings.termsChanged}</span
			>
			<Button size="sm" onclick={() => (comparing = true)}>{t.sheetCompare}</Button>
		{:else if draft.awaitingSave && !draft.starting && canEdit}
			<span role="alert">{t.sheetPreviousSave}</span>
			<Button size="sm" onclick={() => void draft.retrySave()}>{t.sheetRetryPreviousSave}</Button>
		{:else if draft.readingIcon}
			<span role="status">Загрузка значка…</span>
		{:else if draft.invalid}
			<span role="alert">{ru.save.checkFields}</span>
		{:else if draft.error}
			<span role="alert">{draft.error}</span>
		{:else if draft.saving}
			<span role="status">{ru.save.saving}</span>
		{:else if (draft.starting || draft.checking) && canEdit}
			<span role="status">{t.sheetChecking}</span>
		{/if}
	</div>
{:else if draft.error}
	<Callout tone="danger">{draft.error}</Callout>
{/if}

<Dialog
	size="sm"
	title={t.sheetLeave}
	bind:open={() => draft.asking, (value) => !value && draft.decide('stay')}
>
	{t.sheetLeaveHint}
	{#snippet footer()}
		<Button onclick={() => draft.decide('stay')}>{ru.order.disputeStay}</Button>
		<Button onclick={() => draft.decide('discard')}>{t.sheetCancel}</Button>
		<Button
			variant="primary"
			disabled={!draft.canConfirm}
			icon={Check}
			onclick={() => draft.decide('save')}>{t.sheetSave}</Button
		>
	{/snippet}
</Dialog>

{#if conflict && comparing}
	<Dialog bind:open={comparing} size="xl" title={t.sheetCompare} description={t.sheetConflict}>
		<div class="versions">
			{#if conflict.mode === 'template'}
				<div>
					<h3>{t.sheetCurrent} · {t.sheetVersion(conflict.version)}</h3>
					<TemplatePreview
						kind={conflict.theirs.kind}
						template={conflict.theirs}
						{orderId}
						zoomable
					/>
				</div>
				<div>
					<h3>{t.sheetLocal}</h3>
					<TemplatePreview
						kind={draft.template.kind}
						template={draft.template}
						{orderId}
						zoomable
					/>
				</div>
			{:else if draft.terms}
				<Textarea
					readonly
					label={t.sheetCurrent}
					value={conflict.theirs.text}
					hint={conflict.theirs.formatted ? ru.settings.termsNumbered : ru.settings.termsPlain}
					minRows={5}
					maxRows={14}
				/>
				<Textarea
					readonly
					label={t.sheetLocal}
					value={draft.terms.value.text}
					hint={draft.terms.value.formatted ? ru.settings.termsNumbered : ru.settings.termsPlain}
					minRows={5}
					maxRows={14}
				/>
			{/if}
		</div>
		{#snippet footer()}
			<Button onclick={() => (comparing = false)}>{ru.order.disputeStay}</Button>
			<Button
				onclick={() => {
					comparing = false;
					draft.cancel();
				}}>{ru.order.takeNew}</Button
			>
			<Button
				variant="primary"
				disabled={!canEdit}
				onclick={() => {
					comparing = false;
					draft.keepMine();
				}}>{ru.order.keepMine}</Button
			>
		{/snippet}
	</Dialog>
{/if}

<style>
	.confirmation {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		font-size: var(--text-sm);
	}
	[role='alert'] {
		color: var(--danger-text);
	}
	.versions {
		display: grid;
		padding-inline: var(--space-4);
		gap: var(--space-3);
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	:global([data-width='sm']) .versions,
	:global([data-width='xs']) .versions {
		grid-template-columns: minmax(0, 1fr);
	}
	h3 {
		margin: var(--space-1) 0 var(--space-2);
		font-size: var(--text-md);
	}
</style>
