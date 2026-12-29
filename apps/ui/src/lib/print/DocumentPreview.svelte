<!-- The preview of a document (spec 7, plan 6): its pages as pictures, «Сохранить PDF» under the server's
     file name and, in the desktop program, «Печать» (Ctrl/⌘P too; in a browser the key only keeps the
     browser's printing of the page away). A document of several pages has a check box under each page
     (plan 8.2): both buttons take only the checked pages, and with none checked neither works. The
     pictures are `blob:` addresses: they are freed when the preview closes or shows another document, and
     a request still on its way then is called off; what was shown goes with them, the check boxes too.
     Without `request` it is closed. -->
<script lang="ts">
	import { workspaceKeys, shortcutHint } from '#lib/design/workspace-keys.svelte.js';
	import Download from '@lucide/svelte/icons/download';
	import Printer from '@lucide/svelte/icons/printer';
	import { untrack } from 'svelte';
	import type { DocumentKind } from '$api/DocumentKind';
	import type { DocumentPages } from '$api/DocumentPages';
	import { ApiError, errorMessage, errorReason } from '#lib/api/client.js';
	import type { DocumentTarget } from '#lib/api/documents.js';
	import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import { COPIES } from './settings.svelte.js';
	import Select from '#lib/ui/Select.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import { freeUrls, pageSelection, pageUrls } from './pages.js';
	import { preferredThermal, documentSource } from '#lib/labels/routing.svelte.js';
	import { canPrintDirectly } from './platform.js';
	import {
		documentName,
		documentTitle,
		isLabel,
		printTarget,
		preview,
		previewPages,
		printDocument,
		savePdf,
		type PreviewRequest,
		type PrintOptions
	} from './print.svelte.js';

	type Target = DocumentTarget;

	let {
		request,
		load = previewPages,
		save = savePdf,
		print = canPrintDirectly() ? printDocument : null,
		onclose
	}: {
		/** What is shown; null: the preview is closed. */
		request: PreviewRequest | null;
		/** The pages of a document (the server's by default; the showcase has its own). */
		load?: (
			kind: DocumentKind,
			target: Target,
			signal: AbortSignal,
			pages?: string
		) => Promise<DocumentPages>;
		/** «Сохранить PDF» of the checked pages (`undefined` — all of them); throws what to say. */
		save?: (kind: DocumentKind, target: Target, pages?: string) => Promise<void>;
		/** «Печать»: only where the program prints by itself; null — no button. */
		print?: ((kind: DocumentKind, target: Target, opts: PrintOptions) => void) | null;
		/** The preview is closed (✕, Esc, «Печать»). */
		onclose: () => void;
	} = $props();

	const t = ru.print;

	/** The document shown: the one asked for, or another of the same order chosen here. */
	let kind = $state<DocumentKind>('intake_act');
	$effect.pre(() => {
		const r = request;
		if (r) untrack(() => (kind = r.kind));
	});
	const kinds = $derived(request?.kinds ?? []);
	const plan = $derived(
		request && !request.standard && documentSource(kind, request.target) ? preferredThermal() : null
	);
	const kindItems = $derived(kinds.map((k) => ({ value: k, label: documentName(k) })));

	const exactIntake = $derived(kind === 'intake_act' && request?.target.intakeCopies !== undefined);
	let copies = $derived(
		exactIntake
			? 1
			: request?.kind === kind && request.copies !== undefined
				? request.copies
				: printTarget(kind).copies
	);
	const act = $derived(!isLabel(kind));

	interface Shown {
		target: Target;
		layout: DocumentPages['layout'];
		urls: string[];
		widthMm: number;
		barcodeTextOnly: boolean;
		qrMinSizeMm: DocumentPages['qr_min_size_mm'];
		standardFallback: boolean;
		splitActs: number;
	}
	let shown = $state.raw<Shown | null>(null);
	/** The check boxes of the pages shown, a page each; every page is checked when it comes. */
	let checked = $state<boolean[]>([]);
	/** The checked pages for the server: null — all of them, '' — none (nothing to print). */
	let summaryOnly = $state(false);
	const selection = $derived(summaryOnly ? '1' : pageSelection(checked));
	const nothingChecked = $derived(selection === '');
	const checklist = $derived(!!request?.target.checklist);
	let stale = $state(false);
	const unavailable = $derived(nothingChecked || (checklist && (!shown || stale)));
	let error = $state<string | null>(null);
	/** «Повторить» asks again. */
	let attempt = $state(0);

	$effect(() => {
		const r = request;
		const k = kind;
		void attempt;
		if (!r) return;
		const active = sessionGuard();
		const controller = new AbortController();
		let urls: string[] = [];
		load(k, r.target, controller.signal, summaryOnly ? '1' : undefined).then(
			(doc) => {
				if (controller.signal.aborted || !active()) return;
				try {
					urls = pageUrls(doc.pages);
				} catch {
					error = t.pagesFailed;
					return;
				}
				checked = urls.map(() => true);
				shown = {
					target:
						r.target.checklist && doc.checklist_version != null
							? { ...r.target, checklistVersion: doc.checklist_version }
							: r.target,
					urls,
					widthMm: doc.width_mm,
					layout: doc.layout,
					barcodeTextOnly: doc.barcode_text_only,
					qrMinSizeMm: doc.qr_min_size_mm ?? null,
					standardFallback: doc.standard_fallback,
					splitActs: doc.split_acts ?? 0
				};
			},
			(e: unknown) => {
				if (!controller.signal.aborted && active())
					error = r.target.checklist ? errorReason(e) : errorMessage(e);
			}
		);
		return () => {
			controller.abort();
			freeUrls(urls);
			// Opened again or on another document, it starts from nothing: no freed page, no old failure.
			shown = null;
			stale = false;
			checked = [];
			error = null;
		};
	});

	// Ctrl/⌘P over the preview is its «Печать», in fields too; in a browser it only takes the key.
	$effect(() => {
		if (!request) return;
		return registerHotkey(
			workspaceKeys.value.printAct,
			(e) => {
				if (!e.repeat) printShown();
			},
			{ allowInFields: true, allowWithOverlay: true }
		);
	});

	let saving = $state(false);
	$effect.pre(() => {
		void request;
		saving = false;
	});
	let saveError = $state<string | null>(null);
	$effect.pre(() => {
		void request;
		void kind;
		summaryOnly = false;
		saveError = null;
	});

	async function saveShown() {
		const r = request;
		if (!r || saving || unavailable) return;
		const active = sessionGuard();
		const document = shown;
		saving = true;
		saveError = null;
		try {
			await save(kind, document?.target ?? r.target, selection ?? undefined);
		} catch (e) {
			if (!active() || document !== shown || request !== r) return;
			if (r.target.checklist && e instanceof ApiError && e.status === 409) stale = true;
			else saveError = errorMessage(e);
		} finally {
			if (request === r && active()) saving = false;
		}
	}

	function printShown() {
		const r = request;
		if (!r || unavailable) return;
		if (plan) {
			preview.thermal(kind, shown?.target ?? r.target, plan, selection ?? '');
			return;
		}
		if (!print) return;
		const k = kind;
		const pages = selection;
		const options: PrintOptions = { noPreview: true };
		if (r.standard) options.thermal = null;
		if (pages !== null) options.pages = pages;
		if (act && !exactIntake && copies !== printTarget(k).copies) options.copies = copies;
		const target = shown?.target ?? r.target;
		onclose();
		print(k, target, options);
	}

	const title = $derived(request ? documentTitle(kind, request.target) : '');
</script>

<Sheet bind:open={() => request !== null, (v) => !v && onclose()} {title}>
	{#snippet header()}
		{#if kindItems.length > 1}
			<div class="kind">
				<Select
					label={t.document}
					items={kindItems}
					bind:value={() => kind, (v) => v && (kind = v)}
				/>
			</div>
		{/if}
	{/snippet}

	{#if stale}
		<Callout tone="warning">
			Заказ изменился. Перед печатью или сохранением PDF проверьте новую версию чек-листа.
			<div class="retry">
				<Button size="sm" onclick={() => attempt++}>Обновить предпросмотр</Button>
			</div>
		</Callout>
	{:else if error}
		<Callout tone="danger">
			{error}
			<div class="retry">
				<Button size="sm" onclick={() => attempt++}>{ru.common.retry}</Button>
				{#if checklist}
					<Button size="sm" variant="primary" onclick={() => (summaryOnly = !summaryOnly)}
						>{summaryOnly ? 'Повторить с фото' : 'Открыть только сводку'}</Button
					>
				{/if}
			</div>
		</Callout>
	{:else if shown}
		{#if summaryOnly}
			<Callout tone="warning"
				>Сводка без фотографий
				<div class="retry">
					<Button size="sm" onclick={() => (summaryOnly = false)}>Повторить с фото</Button>
				</div>
			</Callout>
		{/if}
		{#if shown.standardFallback}<Callout tone="warning">{t.standardFallback}</Callout>{/if}
		{#if shown.barcodeTextOnly}<Callout tone="warning">{t.barcodeTextOnly}</Callout>{/if}
		{#if shown.qrMinSizeMm !== null}
			<Callout tone="warning">{t.qrTooSmall(shown.qrMinSizeMm)}</Callout>
		{/if}
		{#if act}
			{@const count = print ? copies : 1}
			{@const sheets = checked.filter(Boolean).length * count}
			{#if shown.splitActs > 0}<Callout tone="warning">{t.splitAct}</Callout>{/if}
			<div class="copies">
				{#if print && !exactIntake}
					<QuantityInput
						label={checklist ? 'Копий чек-листа' : t.actCopies}
						help={checklist ? 'Одна копия включает все выбранные листы чек-листа.' : t.oneJob}
						min={COPIES.min}
						max={COPIES.max}
						bind:value={copies}
					/>
				{/if}
				<div>
					{#if !nothingChecked}
						<p>
							{t.printCount(
								sheets,
								selection === null ? count * (shown.layout === 'one_per_page' ? 1 : 2) : null
							)}
						</p>
					{/if}
					{#if !print}<small>{t.pdfCount}</small>{/if}
				</div>
			</div>
		{/if}
		<div class="pages" style:--page-width="{shown.widthMm}mm">
			{#each shown.urls as url, i (url)}
				<div class="sheet">
					<img class="page" src={url} alt={t.page(i + 1, shown.urls.length)} />
					{#if shown.urls.length > 1}
						<Checkbox
							label={t.pageToPrint(i + 1)}
							bind:checked={() => checked[i] ?? false, (v) => (checked[i] = v)}
						/>
					{/if}
				</div>
			{/each}
		</div>
	{:else}
		<div class="loading" aria-busy="true" aria-label={t.pagesLoading}>
			<Skeleton height="24rem" />
		</div>
	{/if}

	{#snippet footer()}
		{#if saveError}<p class="failed" role="alert">{saveError}</p>{/if}
		{#if nothingChecked}<p class="none">{t.noPagesChecked}</p>{/if}
		<Button icon={Download} busy={saving} disabled={unavailable} onclick={() => void saveShown()}
			>{t.savePdf}</Button
		>
		{#if print || plan}
			<Button
				variant="primary"
				icon={Printer}
				{...shortcutHint(workspaceKeys.value.printAct)}
				disabled={unavailable}
				onclick={printShown}>{plan ? 'На термопринтер' : t.printButton}</Button
			>
		{/if}
	{/snippet}
</Sheet>

<style>
	.retry {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		margin-block-start: var(--space-2);
	}

	.copies {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		margin-block-end: var(--space-3);
	}
	.copies p {
		margin: 0;
		font-weight: 500;
	}
	.copies small {
		color: var(--text-2);
	}
	.kind {
		max-width: 20rem;
	}
	.pages {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--space-4);
		padding: var(--space-2) 0 var(--space-4);
	}
	/* A page and, under it, its check box when there are several. */
	.sheet {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--space-2);
		max-width: 100%;
	}
	/* A page in its own size where it fits (a label is small), never wider than the sheet. */
	.page {
		display: block;
		width: var(--page-width);
		max-width: 100%;
		height: auto;
		border: 1px solid var(--border);
		box-shadow: var(--shadow-md);
	}
	.loading {
		padding: var(--space-2) 0;
	}
	.failed {
		flex: 1 0 100%;
		margin: 0;
		color: var(--danger-text);
		text-align: end;
	}
	.none {
		flex: 1 0 100%;
		margin: 0;
		color: var(--text-3);
		text-align: end;
	}
</style>
