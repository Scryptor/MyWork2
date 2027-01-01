<script lang="ts">
	import Building2 from '@lucide/svelte/icons/building-2';
	import Image from '@lucide/svelte/icons/image';
	import Package from '@lucide/svelte/icons/package';
	import QrCode from '@lucide/svelte/icons/qr-code';
	import { onDestroy } from 'svelte';
	import { resolve } from '$app/paths';
	import type { DocumentKind } from '$api/DocumentKind';
	import type { DocumentTermsInfo } from '$api/DocumentTermsInfo';
	import { errorReason } from '#lib/api/client.js';
	import { updateSettings } from '#lib/api/catalogs.js';
	import { getDocumentTermsOrNull } from '#lib/api/document-templates.js';
	import { app } from '#lib/app/context.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { documentName, openPreview } from '#lib/print/print.svelte.js';
	import DocumentTerms from '#lib/settings/DocumentTerms.svelte';
	import FirmLinks from '#lib/settings/FirmLinks.svelte';
	import FirmLogo from '#lib/settings/FirmLogo.svelte';
	import SaveNote from '#lib/settings/SaveNote.svelte';
	import {
		closeSettingsEditor,
		createSettingsEditor
	} from '#lib/settings/settings-editor.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.settings;
	const help = ru.help.documents;
	let info = $state.raw<DocumentTermsInfo | null | undefined>();
	const editor = createSettingsEditor({
		can: () => app.can('settings_manage'),
		refreshAccess: () => app.refreshMe(),
		termsAvailable: () => !!info,
		settings: () => app.settings,
		save: updateSettings,
		refresh: () => app.refreshCatalogs()
	});
	const s = $derived(app.settings);
	const server = $derived(app.server);
	const locked = $derived(!editor.canEdit);
	const acts: DocumentKind[] = [
		'intake_act',
		'issue_act',
		'warranty_intake_act',
		'warranty_issue_act',
		'blank_intake_act'
	];
	const labels: DocumentKind[] = ['sticker', 'cell_sticker', 'calibration'];
	const fields: Record<string, string> = {
		firm_phone: t.firmPhone,
		firm_details: t.firmDetails,
		firm_legal_details: t.firmLegal,
		intake_terms: t.intakeTerms,
		issue_terms: t.issueTerms,
		client_part_warranty: t.clientPartWarranty,
		status_url: t.statusUrl,
		firm_links: t.qrLinks
	};

	let firmOpen = $state(false);
	let partOpen = $state(false);
	let infoError = $state<string>();
	let reload = $state(0);
	$effect(() => {
		// Обновление справочников не меняет сервер и не сбрасывает открытые секции.
		void server;
		void reload;
		info = undefined;
		infoError = undefined;
		if (locked) return;
		let current = true;
		void getDocumentTermsOrNull().then(
			(result) => {
				if (current) info = result;
			},
			(error) => {
				if (current) infoError = errorReason(error);
			}
		);
		return () => {
			current = false;
		};
	});

	const contracts = Object.values(editor.terms);
	let resolveDiscard = $state.raw<((ok: boolean) => void) | null>(null);
	let closed = false;
	let iconReading = $state.raw<Promise<void>>();
	let logoSaving = $state.raw<Promise<void>>();
	let logoFailure = $state<string>();
	const settingsFailure = $derived(
		editor.lastError && editor.pendingFields().length
			? t.documentFailure(
					editor
						.pendingFields()
						.map((field) => fields[field] ?? field)
						.join(', '),
					errorReason(editor.lastError)
				)
			: undefined
	);

	const failure = $derived(
		[settingsFailure, logoFailure && t.documentFailure(t.logo, logoFailure)]
			.filter(Boolean)
			.join('. ') || undefined
	);

	async function flushDocuments() {
		let saved = await editor.flush();
		while (!closed && (logoSaving || iconReading)) {
			await Promise.all([logoSaving, iconReading]);
			// За это время могли изменить поля или нажать «Повторить».
			// Ждём текущую запись, но не повторяем отказанную без команды пользователя.
			saved = !closed && (await editor.flush({ retryFailed: false }));
		}
		return saved && !logoFailure;
	}

	function collapse(open: boolean) {
		if (!open && editor.state === 'saving') void editor.flush({ retryFailed: false });
	}

	async function sample(kind: DocumentKind) {
		const saved = await flushDocuments();
		if (closed) return;
		if (!saved) toast.show({ message: t.sampleUnsaved(failure ?? ru.save.checkFields) });
		openPreview(kind, {});
	}

	function decideDiscard(ok: boolean) {
		if (!resolveDiscard) return;
		if (ok) {
			editor.discard();
			logoFailure = undefined;
		}
		resolveDiscard(ok);
		resolveDiscard = null;
	}

	// Одна защита для ссылки «Изменить», переходов с клавиатуры и кнопки «Назад».
	leaveGuard({
		editor: () => (closed ? null : editor),
		unsaved: () =>
			!!iconReading || !!logoSaving || !!logoFailure || editor.pendingFields().length > 0,
		saved: async () => {
			if (await flushDocuments()) return true;
			if (closed) return false;
			if (contracts.some((c) => c.conflict)) {
				toast.show({ message: t.chooseTerms });
				return false;
			}
			if (failure) {
				return new Promise<boolean>((resolve) => {
					resolveDiscard = resolve;
				});
			}
			return false;
		}
	});

	onDestroy(() => {
		closed = true;
		decideDiscard(false);
		closeSettingsEditor(editor);
	});
</script>

{#snippet documents(title: string, kinds: DocumentKind[])}
	<Card>
		<h2>{title}</h2>
		<ul class="documents" aria-label={title} data-sveltekit-preload-data="off">
			{#each kinds as kind (kind)}
				<li>
					<span>{documentName(kind)}</span>
					<span class="buttons">
						<Button
							size="sm"
							aria-label={ru.print.sampleOf(documentName(kind))}
							onclick={() => void sample(kind)}>{ru.print.sampleButton}</Button
						>
						{#if !locked && info !== undefined && kind !== 'calibration'}
							<Button
								size="sm"
								href={resolve(`templates/${kind}`)}
								aria-label={ru.templates.editOf(documentName(kind))}
								>{ru.templates.editButton}</Button
							>
						{/if}
					</span>
				</li>
			{/each}
		</ul>
	</Card>
{/snippet}

{#snippet text(
	field: 'firm_details' | 'firm_legal_details' | 'client_part_warranty',
	hint: readonly string[]
)}
	<Textarea
		label={fields[field]}
		help={hint}
		minRows={3}
		maxRows={16}
		readonly={locked}
		error={editor.fieldError(field)}
		bind:value={() => editor.value(field, s[field]) ?? '', (v) => editor.edit(field, v)}
		onblur={() => void editor.flush({ retryFailed: false })}
	/>
{/snippet}

<h1>{t.documents}</h1>
{#if locked}<Callout tone="info">{t.readOnly}</Callout>{/if}
<div class="columns" class:wide={display.cardColumns}>
	<div class="catalog">
		{@render documents(ru.print.actsList, acts)}
		{@render documents(ru.print.labelsList, labels)}
		<p>{ru.print.documentsNote}</p>
	</div>
	<div class="common">
		<div class="heading">
			<h2>{t.commonDocuments}</h2>
			<SaveNote {editor} {failure} />
		</div>
		{#if infoError}
			<Callout tone="danger">
				{t.termsUnavailable(infoError)}
				<Button size="sm" onclick={() => reload++}>{ru.common.retry}</Button>
			</Callout>
		{:else if info === null}
			<Callout tone="info">{t.termsLegacy}</Callout>
		{/if}
		<Card padding="none">
			<Disclosure
				title={t.firmSection}
				icon={Building2}
				bind:expanded={
					() => firmOpen,
					(open) => {
						collapse(open);
						firmOpen = open;
					}
				}
			>
				<p>{t.documentsNote}</p>
				<TextInput
					label={t.firmPhone}
					help={help.firmPhone}
					readonly={locked}
					error={editor.fieldError('firm_phone')}
					bind:value={
						() => editor.value('firm_phone', s.firm_phone) ?? '',
						(v) => editor.edit('firm_phone', v)
					}
					onblur={() => void editor.flush({ retryFailed: false })}
				/>
				{#if firmOpen}
					{@render text('firm_details', help.firmDetails)}
					{@render text('firm_legal_details', help.firmLegal)}
				{/if}
			</Disclosure>
			{#each ['intake', 'issue'] as const as group (group)}
				<div class="section"><DocumentTerms {group} {editor} {info} /></div>
			{/each}
			<div class="section">
				<Disclosure
					title={t.clientPartSection}
					icon={Package}
					bind:expanded={
						() => partOpen,
						(open) => {
							collapse(open);
							partOpen = open;
						}
					}
				>
					{#if partOpen}
						{@render text('client_part_warranty', help.clientPartWarranty)}
					{/if}
				</Disclosure>
			</div>
			<div class="section">
				<Disclosure title={t.linksSection} icon={QrCode}>
					<p>{app.firmLinkIconsSupported ? t.qrLinksWithIcons : t.qrLinksNote}</p>
					<FirmLinks {editor} bind:reading={iconReading} />
				</Disclosure>
			</div>
			<div class="section">
				<Disclosure title={t.logo} icon={Image} meta={logoSaving ? ru.save.saving : undefined}>
					<FirmLogo canEdit={!locked} bind:saving={logoSaving} bind:failure={logoFailure} />
				</Disclosure>
			</div>
		</Card>
	</div>
</div>

{#if resolveDiscard}
	<ConfirmDialog
		bind:open={
			() => !!resolveDiscard,
			(open) => {
				if (!open) decideDiscard(false);
			}
		}
		title={ru.save.discardTitle}
		description={t.discardDocuments(failure ?? ru.save.checkFields)}
		confirmLabel={ru.save.discard}
		onconfirm={() => decideDiscard(true)}
	/>
{/if}

<style>
	h1,
	h2 {
		margin: 0;
		font-weight: 600;
	}
	h1 {
		font-size: var(--text-xl);
	}
	h2 {
		font-size: var(--text-lg);
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.columns {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
		align-items: start;
	}
	.wide {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.catalog,
	.common {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.wide .catalog {
		position: sticky;
		top: var(--space-4);
		max-height: calc(100dvh - var(--topbar-height) - 2 * var(--space-4));
		overflow-y: auto;
	}
	.heading {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.documents {
		margin: var(--space-2) 0 0;
		padding: 0;
		list-style: none;
	}
	.documents li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2) 0;
		overflow-wrap: anywhere;
	}
	.documents li + li,
	.section {
		border-top: 1px solid var(--border);
	}
	.documents li:last-child {
		padding-bottom: 0;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	:global([data-width='xs']) .documents li {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
