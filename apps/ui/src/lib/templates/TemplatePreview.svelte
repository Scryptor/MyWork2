<!-- Изображения и области одного ответа становятся доступными вместе, после загрузки всех PNG. -->
<script lang="ts">
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import type { CodeDiagnostic } from '$api/CodeDiagnostic';
	import type { DocumentKind } from '$api/DocumentKind';
	import type { DocumentPages } from '$api/DocumentPages';
	import type { EditorPage } from '$api/EditorPage';
	import type { EditorRegion } from '$api/EditorRegion';
	import type { Template } from '$api/Template';
	import type { TermsDraft } from '$api/TermsDraft';
	import type { TemplatePreview } from '$api/TemplatePreview';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { previewTemplate } from '#lib/api/document-templates.js';
	import { documentQuery } from '#lib/api/documents.js';
	import { ru } from '#lib/i18n/ru.js';
	import { sameValue } from '#lib/orders/merge.js';
	import { freeUrls, pageUrls } from '#lib/print/pages.js';
	import { documentOptions, isLabel } from '#lib/print/print.svelte.js';
	import { withReadTimeout } from '#lib/support/read-timeout.js';
	import Callout from '#lib/ui/Callout.svelte';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import { onDestroy, untrack, type Snippet } from 'svelte';
	import { templateErrors } from './editor.svelte.js';
	import { createPreviewQueue } from './preview-queue.js';
	import { matchesImage, sameTarget, sheetRegions, type SheetTarget } from './sheet-geometry.js';
	import { isEditableTarget } from '#lib/design/editable.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { formatMm } from '#lib/print/settings.svelte.js';
	import type { SheetDraft } from './sheet-draft.svelte.js';
	import { blockAt, type BlockPath } from './ops.js';
	import { mm } from './sheet-move.js';
	import { createSheetMotion, type OnSheetMove } from './sheet-motion.svelte.js';
	import SheetActions from './SheetActions.svelte';
	import SheetPage from './SheetPage.svelte';
	import InlineField from './InlineField.svelte';
	import type { InlineEdit } from './sheet-text.js';

	let {
		kind,
		template,
		orderId,
		revision = 0,
		termsDraft,
		onvalidate,
		ondiagnostics,
		onselect,
		onedit,
		inline,
		draft,
		onmoved,
		selected,
		marginTarget,
		enabled = true,
		zoomable = false,
		actions
	}: {
		kind: DocumentKind;
		template: Template;
		orderId: number | null;
		revision?: number;
		termsDraft?: TermsDraft | null;
		onvalidate?: SheetDraft['validate'];
		ondiagnostics?: (diagnostics: readonly CodeDiagnostic[]) => void;
		/** Только у актов на сервере с поддержкой редактора листа. */
		onselect?: (region: EditorRegion, revision: number) => void;
		onedit?: (region: EditorRegion, revision: number, page: number) => void;
		inline?: InlineEdit | null;
		selected?: SheetTarget | null;
		marginTarget?: BlockPath | 'page';
		draft?: SheetDraft | null;
		onmoved?: OnSheetMove;
		enabled?: boolean;
		/** В сравнении версий доступен масштаб без кнопок поверх образцов. */
		zoomable?: boolean;
		actions?: Snippet<[EditorRegion, number]>;
	} = $props();

	const t = ru.templates;
	const interactive = $derived(!!onselect && !isLabel(kind));
	const canZoom = $derived(zoomable || interactive);
	type Request = { kind: DocumentKind; body: TemplatePreview; revision: number };
	type View = {
		request: Request;
		urls: string[];
		width: number;
		pages?: EditorPage[];
		warnings: string[];
		invalid: boolean;
	};
	let view = $state.raw<View | null>(null);
	let failure = $state.raw<{ title?: string; lines: string[]; retry?: boolean } | null>(null);
	let attempt = $state(0);
	let cancelLoading: (() => void) | null = null;
	const request = $derived.by((): Request => {
		void attempt;
		const q = documentQuery('png', documentOptions(kind));
		const body: TemplatePreview = {
			template,
			printer_dpi: q.printer_dpi,
			label_w_mm: q.label_w_mm,
			label_h_mm: q.label_h_mm,
			offset_x_mm: q.offset_x_mm,
			offset_y_mm: q.offset_y_mm
		};
		if (orderId !== null) body.order_id = orderId;
		if (termsDraft && !isLabel(kind)) body.terms_draft = termsDraft;
		if (interactive) body.include_regions = true;
		return { kind, body, revision };
	});
	const fresh = $derived(view?.request === request && !failure);
	let viewport = $state<HTMLDivElement>();
	let papers = $state<HTMLDivElement[]>([]);
	const anchor = $derived.by(() => {
		if (!view?.pages || !inline || view.request.body.order_id !== (orderId ?? undefined)) return;
		const { target, role, page: index } = inline;
		let first;
		for (const [i, page] of view.pages.entries()) {
			const region = sheetRegions(page, view.request.body.template).find(
				(r) => r.role === role && sameTarget(r, target)
			);
			const paper = papers[i];
			if (!region || !paper) continue;
			const spot = { page, region, paper, src: view.urls[i] };
			if (index === i) return spot;
			first ??= spot;
		}
		return first;
	});
	let wasLeft = $state(false);
	const clientPosition = $derived(
		view?.pages?.flatMap((page) => page.regions).find((r) => r.role === 'client')?.rect_mm.x
	);
	const movedRight = $derived(
		draft?.active && fresh && wasLeft && clientPosition !== undefined && clientPosition > 148.5
	);
	const motion = createSheetMotion(
		() => ({ draft, pages: view?.pages, template, selected, enabled, fresh, failed: !!failure }),
		(target) => {
			if (enabled && fresh && view) onselect?.(target, view.request.revision);
		},
		() => viewport?.focus({ preventScroll: true }),
		(...args) => onmoved?.(...args)
	);
	function keydown(event: KeyboardEvent) {
		if (
			!draft ||
			event.defaultPrevented ||
			event.isComposing ||
			event.altKey ||
			event.metaKey ||
			event.ctrlKey ||
			layers.blocking ||
			isEditableTarget(event.target) ||
			!(event.target instanceof Node) ||
			!viewport?.contains(event.target)
		)
			return;
		// После Tab фокус может быть на другой, ещё не выбранной части.
		// Захват мыши запрещает стрелки и до первого pointermove.
		if (
			!motion.holding &&
			event.target !== viewport &&
			(!(event.target instanceof HTMLButtonElement) ||
				event.target.getAttribute('aria-pressed') !== 'true')
		)
			return;
		if (motion.step(event.key, event.shiftKey)) event.preventDefault();
	}

	function checkedPages(doc: DocumentPages, images: HTMLImageElement[]) {
		const pages = doc.editor_pages;
		if (!pages?.length || pages.length !== images.length || doc.standard_fallback) return;
		const first = pages[0]!;
		if (
			Math.abs(first.width_mm - doc.width_mm) > 0.001 ||
			Math.abs(first.height_mm - doc.height_mm) > 0.001
		)
			return;
		if (!pages.every((page, i) => matchesImage(page, images[i]!, doc.dpi))) return;
		return pages;
	}

	function prepare(
		input: Request,
		doc: DocumentPages,
		urls: string[],
		images: HTMLImageElement[]
	): View {
		const pages = input.body.include_regions ? checkedPages(doc, images) : undefined;
		const issues = new Set(pages?.flatMap((page) => page.issues.map((i) => i.code)));
		const warnings: string[] = [];
		if (doc.split_acts > 0) warnings.push(ru.print.splitPreview(urls.length));
		if (doc.barcode_text_only) warnings.push(ru.print.barcodeTextOnly);
		if (doc.qr_min_size_mm != null) warnings.push(ru.print.qrTooSmall(doc.qr_min_size_mm));
		if (issues.has('region_limit')) warnings.push(t.sheetRegionLimit);
		if (issues.has('ambiguous')) warnings.push(t.sheetAmbiguous);
		if (issues.has('overlap')) warnings.push(t.sheetOverlap);
		if (issues.has('outside')) warnings.push(t.sheetOutside);
		return {
			request: input,
			urls,
			pages,
			width: doc.width_mm,
			warnings,
			invalid: doc.standard_fallback || issues.has('overlap') || issues.has('outside')
		};
	}

	// Декодирование устаревшего PNG можно не ждать. Сетевой запрос очередь всегда
	// доводит до конца, чтобы в Typst одновременно не работали два задания.
	const pngError = Symbol();

	async function loadImage(url: string) {
		const png = new Image();
		if (typeof png.decode === 'function') {
			png.src = url;
			await png.decode();
		} else {
			await new Promise<void>((resolve, reject) => {
				png.onload = () => resolve();
				png.onerror = () => reject(pngError);
				png.src = url;
			});
		}
		return png;
	}

	async function load(input: Request, signal: AbortSignal) {
		// Оставляем запас над запуском рендера и расчётом. Если чтение не реагирует
		// на abort, всё равно отпускаем очередь и игнорируем запоздалый результат.
		const doc = await withReadTimeout(signal, 120_000, (read) => {
			const deadline = new Promise<never>((_, reject) => {
				read.addEventListener(
					'abort',
					() => reject(new ApiError(0, 'network', t.sheetTimeout, null)),
					{ once: true }
				);
			});
			return Promise.race([deadline, previewTemplate(input.kind, input.body, read)]);
		});
		if (signal.aborted || input !== request) return null;
		try {
			const urls = pageUrls(doc.pages);
			if (!urls.length && (onvalidate || input.body.include_regions)) throw pngError;
			let cancel!: () => void;
			const cancelled = new Promise<null>((resolve) => {
				cancel = () => resolve(null);
			});
			cancelLoading = () => {
				freeUrls(urls);
				cancel();
				cancelLoading = null;
			};
			const images = await Promise.race([cancelled, Promise.all(urls.map(loadImage))]);
			if (!images || signal.aborted || input !== request) return null;
			return prepare(input, doc, urls, images);
		} catch {
			throw pngError;
		}
	}

	let sent: Request | null = null;
	const queue = createPreviewQueue(load, {
		delayMs: 400,
		onresult(next) {
			if (!next || next.request !== request) return;
			cancelLoading = null;
			ondiagnostics?.([]);
			// Пересечение может обнаружиться только при вёрстке, например
			// из-за защитного поля QR. Отказавшую картинку не показываем.
			if (
				next.invalid &&
				next.pages &&
				view &&
				view.request.body.order_id === next.request.body.order_id
			) {
				// Даем исправлять прежние ошибки по одной. Пока осталась хотя бы
				// одна, общая проверка по-прежнему запрещает запись.
				const previous = view.pages;
				const issue = next.pages.flatMap((page, index) =>
					page.issues.filter(
						(i) =>
							(i.code === 'overlap' || i.code === 'outside') &&
							!previous?.[index]?.issues.some(
								(old) => old.code === i.code && sameValue(old.path, i.path)
							)
					)
				)[0];
				if (
					issue &&
					motion.recover(
						next.request.revision,
						t.sheetRestored(issue.code === 'overlap' ? t.sheetOverlap : t.sheetOutside)
					)
				) {
					freeUrls(next.urls);
					return;
				}
			}
			const missing = next.request.body.include_regions && !next.pages;
			failure = missing ? { lines: [t.sheetMappingFailed], retry: true } : null;
			// Если это первое открытие, можно разглядеть PNG без кнопок.
			// При повторе оставляем последний проверенный лист до согласованного ответа.
			if (missing && view) freeUrls(next.urls);
			else {
				if (view) freeUrls(view.urls);
				view = next;
				if (!draft?.active && !draft?.starting)
					wasLeft =
						template.layout === 'two_across' &&
						!!next.pages?.length &&
						next.pages.length > 1 &&
						next.pages.some((page) =>
							page.regions.some((r) => r.role === 'client' && r.rect_mm.x < 148.5)
						);
			}
			if (!missing) motion.received(next.request.revision);
			onvalidate?.(next.request.revision, !next.invalid && !failure);
		},
		onerror(e) {
			if (sent !== request) return;
			cancelLoading?.();
			const validation = e instanceof ApiError && e.code === 'validation';
			ondiagnostics?.(validation ? (e.body?.diagnostics ?? []) : []);
			if (
				validation &&
				e.status === 422 &&
				!e.body?.diagnostics?.length &&
				view &&
				view.request.body.order_id === sent.body.order_id &&
				motion.recover(
					sent.revision,
					t.sheetRestored(templateErrors(e, sent.body.template).join(' '))
				)
			)
				return;
			failure = validation
				? { title: t.previewFailed, lines: templateErrors(e, sent.body.template) }
				: { lines: [e === pngError ? ru.print.pagesFailed : errorMessage(e)], retry: true };
			if (e === pngError) onvalidate?.(sent.revision, false);
			else onvalidate?.(sent.revision, false, e);
		}
	});

	$effect(() => {
		sent = request;
		failure = null;
		untrack(() => onvalidate?.(request.revision, 'pending'));
		queue.request(request);
		return () => cancelLoading?.();
	});

	onDestroy(() => {
		queue.dispose();
		if (view) freeUrls(view.urls);
	});

	$effect(() => {
		const sheet = draft;
		if (!sheet?.placementError) return;
		const timer = setTimeout(() => sheet.dismissPosition(), 6000);
		return () => clearTimeout(timer);
	});

	// Масштаб влияет только на размер изображения в CSS. 100 % — длина в CSS-миллиметрах.
	const scales = [25, 50, 75, 100, 125, 150, 175, 200, 250, 300];
	const options = scales.map((n) => ({ value: n, label: n + ' %' }));
	let zoom = $state(0);
	let width = $state(0);
	const actual = $derived(
		zoom || (width && view?.width ? Math.round((width * 25.4 * 100) / (view.width * 96)) : 100)
	);
	const less = $derived(scales.findLast((s) => s < actual));
	const more = $derived(scales.find((s) => s > actual));
</script>

<svelte:window onkeydown={keydown} />

<div class="preview" class:interactive class:zoomable={canZoom} aria-busy={!fresh && !failure}>
	{#if canZoom}
		<div class="controls">
			<div class="zoom">
				<IconButton
					label={t.sheetZoomOut}
					icon={Minus}
					disabled={!less}
					onclick={() => (zoom = less ?? zoom)}
				/>
				<div class="scale">
					<Select
						ariaLabel={t.sheetZoom}
						items={options}
						placeholder={actual + ' %'}
						bind:value={
							() => zoom || null,
							(value) => {
								if (value) zoom = value;
							}
						}
					/>
				</div>
				<IconButton
					label={t.sheetZoomIn}
					icon={Plus}
					disabled={!more}
					onclick={() => (zoom = more ?? zoom)}
				/>
				<Button size="sm" title={t.sheetFitWidth} aria-pressed={!zoom} onclick={() => (zoom = 0)}
					>{t.sheetFit}</Button
				>
			</div>
			{#if view && view.request !== request}
				<span class="previous" role="status">{t.sheetPrevious}</span>
			{:else if fresh && enabled && motion.target}
				{@render actions?.(
					motion.target,
					view?.pages?.findIndex((page) => page.regions.includes(motion.target!)) ?? 0
				)}
				{#if draft && draft.mode !== 'terms' && blockAt(template, motion.target.path)?.body.type !== 'typst_code'}
					<SheetActions target={motion.target} onstep={motion.step} ontable={motion.selectTable} />
				{/if}
			{/if}
		</div>
	{/if}
	{#if failure}
		<!-- Ошибки прокручиваются отдельно от последнего успешно построенного листа. -->
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div
			class="diagnostics"
			class:retry={failure.retry}
			role="region"
			aria-label={t.previewFailed}
			tabindex="0"
		>
			<Callout tone="danger" title={failure.title}>
				{#snippet actions()}
					{#if failure?.retry}<Button
							size="sm"
							disabled={interactive && !enabled}
							onclick={() => attempt++}>{ru.common.retry}</Button
						>{/if}
				{/snippet}
				{#if failure.lines.length === 1}
					{failure.lines[0]}
				{:else}
					<ul class="errors">
						{#each failure.lines as line, i (i)}<li>{line}</li>{/each}
					</ul>
				{/if}
			</Callout>
		</div>
	{:else if view && fresh}
		{#if movedRight}<span class="previous" role="status">{t.sheetClientRight}</span>{/if}
		{#each view.warnings as warning (warning)}<Callout tone="warning">{warning}</Callout>{/each}
	{/if}
	{#if view?.urls.length}
		{@const frame = view}
		{#if motion.moving && motion.guide}
			{@const delta = motion.guide.delta}
			<span class="movement" class:wrong={!!motion.warning} role="status">
				{motion.warning ??
					t.sheetCanPlace + ' ' + t.sheetDelta(formatMm(mm(delta.dx)), formatMm(mm(delta.dy)))}
			</span>
		{:else if draft?.placementError && !failure && enabled}
			<span class="movement wrong" role="status">{draft.placementError}</span>
		{/if}
		<div class="viewport" bind:this={viewport} tabindex="-1">
			<div class="pages" class:stale={view.request !== request} bind:clientWidth={width}>
				{#each frame.urls as url, i (url)}
					{@const page = frame.pages?.[i]}
					{@const alt = ru.print.page(i + 1, frame.urls.length)}
					<figure
						class="page"
						style:width={zoom && canZoom
							? ((page?.width_mm ?? frame.width) * zoom) / 100 + 'mm'
							: '100%'}
					>
						<div class="paper" bind:this={papers[i]}>
							{#if page}
								<SheetPage
									src={url}
									{alt}
									{page}
									{selected}
									template={frame.request.body.template}
									{marginTarget}
									revision={frame.request.revision}
									enabled={enabled && fresh}
									onselect={(region) => {
										if (enabled && fresh && frame === view) motion.select(page, region);
									}}
									onedit={onedit
										? (region) => {
												if (enabled && fresh && frame === view)
													onedit?.(region, frame.request.revision, i);
											}
										: undefined}
									guide={motion.guide}
									ondrag={draft && draft.mode !== 'terms' && draft.mode !== 'file'
										? (region, delta, drop) => motion.pointer(page, region, delta, drop)
										: undefined}
									onhold={motion.hold}
									oncancel={motion.cancel}
								/>
							{:else}
								<img src={url} {alt} />
							{/if}
						</div>
						<figcaption aria-hidden="true">{alt}</figcaption>
					</figure>
				{/each}
			</div>
			{#if inline && draft?.active && viewport}
				<InlineField
					{draft}
					{viewport}
					target={inline.target}
					{anchor}
					src={fresh ? anchor?.src : undefined}
				/>
			{/if}
		</div>
	{:else if !failure}
		<div aria-label={t.previewLoading}>
			<Skeleton height="24rem" />
		</div>
	{/if}
</div>

<style>
	.movement {
		position: absolute;
		bottom: var(--space-2);
		left: var(--space-2);
		right: var(--space-2);
		z-index: 1;
		pointer-events: none;
		background: var(--surface);
		color: var(--accent-text);
		padding: var(--space-2);
		box-shadow: var(--shadow-md);
		font-size: var(--text-sm);
	}
	.movement.wrong {
		color: var(--danger-text);
	}
	.preview {
		position: relative;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.controls,
	.zoom {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.controls {
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.scale {
		width: 5.75rem;
	}
	@media (pointer: coarse) {
		.scale {
			width: 6.25rem;
		}
	}
	.previous {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.diagnostics {
		max-height: min(16rem, 30vh);
		overflow: auto;
		overflow-wrap: anywhere;
	}
	/* Высокий лист сжимал строку с кнопкой повтора до половины высоты. */
	.diagnostics.retry {
		flex-shrink: 0;
	}
	.errors {
		margin: 0;
		padding-inline-start: var(--space-4);
	}
	.zoomable .viewport {
		position: relative;
		min-height: 0;
		max-height: 60vh;
		overflow: auto;
		padding: var(--space-1);
	}
	.interactive {
		height: 100%;
	}
	.interactive .viewport {
		max-height: none;
	}
	:global([data-width='sm']) .interactive,
	:global([data-width='xs']) .interactive {
		height: auto;
	}
	:global([data-width='sm']) .interactive .viewport,
	:global([data-width='xs']) .interactive .viewport {
		max-height: 70vh;
	}
	.pages {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.pages.stale {
		opacity: 0.45;
	}
	.page {
		flex: none;
		margin: 0 auto;
	}
	.paper {
		outline: 1px solid var(--border);
		box-shadow: var(--shadow-md);
		background: var(--surface);
	}
	.paper img {
		display: block;
		width: 100%;
		height: auto;
	}
	figcaption {
		margin-top: var(--space-1);
		color: var(--text-3);
		font-size: var(--text-xs);
		text-align: center;
	}
</style>
