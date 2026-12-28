<!-- У актов лист открывается первым. Для наклеек и прежнего сервера остаются три панели редактора. -->
<script lang="ts">
	import { setContext, tick, untrack } from 'svelte';
	import { SHEET_CONTEXT } from './sheet-draft.svelte.js';
	import { workspaceKeys, shortcutHint } from '#lib/design/workspace-keys.svelte.js';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import LayoutTemplate from '@lucide/svelte/icons/layout-template';
	import Ruler from '@lucide/svelte/icons/ruler';
	import PanelLeft from '@lucide/svelte/icons/panel-left';
	import PanelRight from '@lucide/svelte/icons/panel-right';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import Redo2 from '@lucide/svelte/icons/redo-2';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import type { EditorRegion } from '$api/EditorRegion';
	import { sameTarget, type SheetTarget } from './sheet-geometry.js';
	import type { DocumentKind } from '$api/DocumentKind';
	import type { DocumentTermsInfo } from '$api/DocumentTermsInfo';
	import { errorReason } from '#lib/api/client.js';
	import {
		documentFields,
		getDocumentTermsOrNull,
		listTemplates
	} from '#lib/api/document-templates.js';
	import { listOrders } from '#lib/api/orders.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { isEditableTarget, matchShortcut, registerHotkey } from '#lib/design/hotkeys.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import { deviceOf } from '#lib/orders/view.js';
	import { documentName, forOrder } from '#lib/print/print.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import BlockList from './BlockList.svelte';
	import SheetConfirmation from './SheetConfirmation.svelte';
	import type { TemplateEditor } from './editor.svelte.js';
	import { createOrderSearch } from './order-search.svelte.js';
	import { blockAt, type BlockPath } from './ops.js';
	import type { DocumentField } from '$api/DocumentField';
	import type { TermsGroup } from '$api/TermsGroup';
	import {
		recoverText,
		replaceText,
		resolveText,
		SHEET_TEXT,
		type SheetText,
		type TextInputState
	} from './sheet-text.js';
	import Textarea from '#lib/ui/Textarea.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import TermsButtons from './TermsButtons.svelte';
	import Properties from './Properties.svelte';
	import SheetMargins from './SheetMargins.svelte';
	import TemplateFileMenu from './TemplateFileMenu.svelte';
	import TemplatePreview from './TemplatePreview.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	let { editor, termsInfo }: { editor: TemplateEditor; termsInfo: DocumentTermsInfo | null } =
		$props();

	const t = ru.templates;
	const kind = $derived(editor.kind);
	const sheet = $derived(editor.sheet);
	setContext(SHEET_CONTEXT, () => sheet);
	const busy = $derived(sheet?.starting || sheet?.saving);
	const locked = $derived(!editor.canEdit);
	let first = true;
	let reload = $state(0);
	let info = $state.raw<DocumentTermsInfo | null>(null);
	let infoError = $state<string | null>(null);
	let infoRequest: Promise<void> | undefined;

	let fields = $state.raw<DocumentField[] | null>(null);
	let fieldError = $state<string | null>(null);
	$effect(() => {
		if (!sheet) return;
		void reload;
		let current = true;
		fieldError = null;
		void documentFields(kind).then(
			(list) => {
				if (current && editor.current) fields = list;
			},
			(error) => {
				if (!current || !editor.current) return;
				fieldError = errorReason(error);
				editor.refuse(error);
			}
		);
		return () => {
			current = false;
		};
	});

	// Список бланков с подстановкой договора меняется и после импорта, отмены и замены блока кодом.
	$effect(() => {
		if (!sheet) return;
		void editor.version;
		void reload;
		if (first) {
			first = false;
			info = termsInfo;
			return;
		}
		let current = true;
		info = null;
		infoError = null;
		infoRequest = getDocumentTermsOrNull().then(
			(result) => {
				if (!current || !editor.current) return;
				info = result;
				if (!result) infoError = t.sheetUnsupported;
			},
			(error) => {
				if (!current || !editor.current) return;
				infoError = errorReason(error);
				editor.refuse(error);
			}
		);
		return () => {
			current = false;
		};
	});

	// Список, свойства и предпросмотр работают с одной моделью даже после 409.
	const shown = $derived(sheet?.template ?? editor.template);
	const properties = $derived.by((): TemplateEditor => {
		const draft = sheet;
		if (draft?.mode === 'file') return { ...editor, template: draft.template, selectedPart: null };
		if (draft?.mode !== 'template' && draft?.mode !== 'page') return editor;
		return {
			...editor,
			selected: draft.path ?? 'page',
			selectedPart: draft.selectedPart,
			template: draft.template,
			edit: (next, _field, part) => draft.stage(next, undefined, part)
		};
	});

	function begin() {
		if (editor.selected !== 'page' && sheet && info && fields) {
			showProperties();
			void sheet.begin(editor.selected);
		}
	}

	// «Готовые шаблоны»: the variants the server offers for this document; one replaces the template as a
	// step of the history, which the toast names how to undo.
	const presetItems = $derived<MenuItem[]>(
		editor.presets.map((p) => ({
			label: p.name,
			onselect: () =>
				editor.transition(() => {
					editor.applyPreset(p.template);
					toast.show({
						message: t.presetApplied(p.name, shortcutHint(workspaceKeys.value.undo).title)
					});
				})
		}))
	);

	// «Документ»: every document with a template; the one shown until the list comes.
	let kinds = $state.raw<DocumentKind[]>([]);
	$effect(() => {
		let current = true;
		listTemplates().then(
			(list) => {
				if (current) kinds = list.map((i) => i.kind).filter((k) => k !== 'calibration');
			},
			() => {
				// Without the list the document shown is the only one to choose.
			}
		);
		return () => {
			current = false;
		};
	});
	const kindItems = $derived(
		(kinds.includes(kind) ? kinds : [kind]).map((k) => ({ value: k, label: documentName(k) }))
	);
	function chooseKind(k: DocumentKind | null) {
		if (k !== null && k !== kind) void goto(resolve(`templates/${k}`));
	}

	// «Заказ для примера»: «Пример» (the sample order), or an order found by its number, client or device.
	/** The blank act has no order: its preview is the blank form. */
	const withOrder = $derived(forOrder(kind));
	const orders = createOrderSearch({
		sample: t.sample,
		sampleHint: t.sampleHint,
		find: async (query) =>
			(await listOrders({ query, limit: 20 })).items.map((o) => ({
				id: o.id,
				label: `${ru.order.title(o.id)} · ${deviceOf(o)}`,
				hint: o.client_name || undefined
			}))
	});
	$effect(() => () => orders.dispose());
	const orderId = $derived(withOrder ? orders.orderId : null);
	function chooseOrder(label: string) {
		editor.transition(() => orders.pick(label));
		// Combobox обновляет свою строку вместе с выбором. Пока открыт вопрос,
		// после этого обновления показываем заказ, который остался на листе.
		if (sheet?.asking) void tick().then(orders.leave);
	}

	function undo() {
		if (editor.canUndo) editor.transition(() => editor.undo());
	}
	function redo() {
		if (editor.canRedo) editor.transition(() => editor.redo());
	}
	let propertyPane: HTMLElement;
	let blockList: ReturnType<typeof BlockList>;
	let fileMenu: ReturnType<typeof TemplateFileMenu>;

	// The template's undo and redo, outside the fields: in a field the browser undoes what is typed.
	$effect(() => {
		const offs = [
			registerHotkey(workspaceKeys.value.undo, undo),
			registerHotkey('Mod+Shift+Z', redo),
			registerHotkey('Mod+Y', redo)
		];
		return () => offs.forEach((off) => off());
	});

	// Диалог, меню или список могут исчезнуть раньше всплытия их же Esc.
	// Запоминаем владельца при захвате, не меняя горячие клавиши других экранов.
	let previewPane: HTMLElement;
	let marginPane = $state<HTMLElement>();
	let marginsOpen = $state(false);
	const allowMargins = $derived(!!sheet && sheet.mode !== 'terms' && sheet.mode !== 'file');
	const showMargins = $derived(marginsOpen && allowMargins);
	function toggleMargins() {
		marginsOpen = !marginsOpen;
		if (marginsOpen && display.narrow) pane = 'preview';
	}
	$effect(() => {
		const owned = new WeakSet<KeyboardEvent>();
		function capture(e: KeyboardEvent) {
			if (e.key === 'Escape' && (layers.topKind || sheet?.asking)) owned.add(e);
		}
		function escape(e: KeyboardEvent) {
			if (
				sheet?.saving ||
				e.repeat ||
				e.defaultPrevented ||
				owned.has(e) ||
				layers.topKind ||
				!matchShortcut(e, 'Escape')
			)
				return;
			if (
				isEditableTarget(e.target) &&
				(!(e.target instanceof Element) ||
					(!propertyPane.contains(e.target) &&
						!previewPane.contains(e.target) &&
						!marginPane?.contains(e.target)))
			)
				return;
			if (fileMenu?.cancelRead()) {
				e.preventDefault();
				return;
			}
			if (!sheet || (!sheet.active && !sheet.starting)) return;
			e.preventDefault();
			sheet.cancel();
		}
		window.addEventListener('keydown', capture, true);
		window.addEventListener('keydown', escape);
		return () => {
			window.removeEventListener('keydown', capture, true);
			window.removeEventListener('keydown', escape);
		};
	});

	/** The texts of a file the document does not take; null: nothing to show. */
	let misfit = $state.raw<string[] | null>(null);

	/** A code block is chosen: on a wide screen its code takes half of what the blocks leave. */
	const coding = $derived.by(() => {
		const s = sheet?.path ?? editor.selected;
		return s !== 'page' && blockAt(shown, s)?.body.type === 'typst_code';
	});

	type Pane = 'blocks' | 'properties' | 'preview';
	let pane = $state<Pane>(untrack(() => (sheet ? 'preview' : 'blocks')));
	$effect(() => {
		if (sheet?.mode === 'file') pane = 'preview';
	});
	let blocksOpen = $state(false);
	let propertiesOpen = $state(false);
	const desktop = $derived(!!sheet && !display.narrow);
	const compact = $derived(!!sheet && display.phone);
	// Сначала сворачиваем менее частые команды. При ширине 1280 рядом
	// с выпадающими списками появляется полное боковое меню приложения.
	const iconReset = $derived(!!sheet && display.value.layoutWidth < 1440);
	const iconPresets = $derived(!!sheet && display.value.layoutWidth < (desktop ? 1080 : 700));
	const iconFile = $derived(compact || (desktop && display.value.band === 'md'));
	const uid = $props.id();

	function showProperties() {
		propertiesOpen = true;
		pane = 'properties';
	}

	// Берём путь и часть из одного снимка. Номер из черновика не попадает
	// на исходную строку при Esc, даже если путь таблицы не менялся.
	const selected = $derived.by((): SheetTarget | null => {
		const path = sheet?.path ?? editor.selected;
		const part = sheet?.active ? sheet.selectedPart : editor.selectedPart;
		return path !== 'page' && part ? { ...part, path } : null;
	});
	const selectedName = $derived.by(() => {
		if (!selected) return null;
		const block = blockAt(shown, selected.path);
		if (!block) return null;
		if (selected.row !== null)
			return [
				selected.part === 'label' ? t.rowLabel : t.rowValue,
				t.fieldRow(selected.row + 1)
			].join(' · ');
		if (selected.part === 'signature_left' || selected.part === 'signature_right')
			return t.sheetPart[selected.part];
		return t.blockTypes[block.body.type];
	});

	function selectRegion(region: EditorRegion, revision: number) {
		const ed = editor;
		const draft = sheet;
		if (!draft || !info || !ed.current || revision !== draft.revision || busy) return;
		if (draft.active && selected && sameTarget(selected, region)) return;
		const source = orderId;
		// Завершение активной правки увеличивает ревизию ровно один раз.
		const expected = revision + (draft.active ? 1 : 0);
		const { path, row, part } = region;
		ed.transition(
			() => {
				if (ed !== editor || !ed.current || orderId !== source || draft.revision !== expected)
					return;
				ed.select(path, { row, part });
			},
			{ template: shown, path }
		);
	}

	const source = $derived(selected && fields ? resolveText(shown, selected, fields) : null);
	const terms = $derived(sheet?.terms);
	const termsLabel = $derived(
		terms?.group === 'issue' ? ru.settings.issueTerms : ru.settings.intakeTerms
	);
	// stage меняет объект операции при каждом вводе. Путь начала остаётся
	// тем же до её завершения, в том числе при смене оформления.
	const draftOrigin = $derived(sheet?.originPath);
	const origin = $derived(draftOrigin ?? editor.selected);
	let spot = $state.raw<{ origin: BlockPath; role: EditorRegion['role']; page: number } | null>(
		null
	);
	const inline = $derived(
		!locked && source && spot?.origin === origin && spot ? { ...spot, target: source } : null
	);

	// Одна непрерывная правка исходного выражения, в том числе при паузе
	// автосохранения. Не переносим адреса после смены поля или состава модели.
	let recent: HTMLInputElement | HTMLTextAreaElement | undefined;
	let typing: TextInputState | null = null;
	$effect.pre(() => {
		void origin;
		if (!draftOrigin) spot = null;
		typing = null;
		recent = undefined;
	});
	function changeText(at: SheetTarget, value: string) {
		if (!sheet || !fields || locked || busy || sheet.mode === 'terms') return;
		const target = resolveText(shown, at, fields, typing);
		if (!target) return;
		const next = replaceText(shown, target, value);
		if (sheet.active) sheet.stage(next);
		else editor.edit(next, at.path.join('.') + '.text');
		typing = { target, model: sheet.template };
	}

	// Сохранение выражения меняет версию шаблона и перечень бланков.
	// Ждём обновления после flush, даже когда перед ним справка уже была.
	async function waitForInfo() {
		await tick();
		if (!info) await infoRequest;
		return !!info;
	}

	async function openField(
		at: SheetTarget,
		group?: TermsGroup,
		place?: { role: EditorRegion['role']; page: number }
	) {
		const draft = sheet;
		const ed = editor;
		if (!draft || !fields || !ed.current || !ed.canEdit || busy) return;
		const code = blockAt(shown, at.path)?.body.type === 'typst_code';
		const resume =
			draft.active && selected && sameTarget(selected, at) && draft.terms?.group === group;
		if (!resume) {
			const version = draft.revision + (draft.active ? 1 : 0);
			const order = orderId;
			const model = shown;
			if (draft.active) {
				ed.transition(
					() => {
						if (ed === editor && orderId === order && draft.revision === version)
							void openField(at, group, place);
					},
					{ template: model, path: at.path }
				);
				return;
			}
			ed.select(at.path, { part: at.part, row: at.row });
			if (
				!(await draft.begin(at.path, group, waitForInfo)) ||
				editor !== ed ||
				!ed.current ||
				orderId !== order
			)
				return;
		}
		if (!draft.originPath) return;
		if (code || !place) {
			showProperties();
			await tick();
			if (editor === ed && draft.active && !draft.asking)
				propertyPane.querySelector('textarea')?.focus();
		} else {
			spot = { ...place, origin: draft.originPath };
			pane = 'preview';
			if (resume) {
				await tick();
				previewPane.querySelector<HTMLElement>('textarea,input')?.focus();
			}
		}
	}

	function editRegion(region: EditorRegion, revision: number, page: number, expression = false) {
		if (!sheet || !fields || revision !== sheet.revision) return;
		const target = resolveText(shown, region, fields);
		if (!target && blockAt(shown, region.path)?.body.type !== 'typst_code') {
			selectRegion(region, revision);
			return;
		}
		void openField(region, expression ? undefined : target?.group, { role: region.role, page });
	}

	setContext<SheetText>(SHEET_TEXT, {
		get fields() {
			return fields;
		},
		get enabled() {
			return !!info && !locked && !busy;
		},
		get path() {
			const path = sheet?.path ?? editor.selected;
			return path === 'page' ? null : path;
		},
		change: changeText,
		open: (at, group) => void openField(at, group)
	});

	// При отзыве права остальной редактор недоступен. Поле вне inert
	// оставляет возможность забрать свой ввод до явной отмены.
	function rememberField(event: Event) {
		const el = event.target;
		if (
			el instanceof HTMLTextAreaElement ||
			(el instanceof HTMLInputElement &&
				el.type === 'text' &&
				!el.inputMode &&
				!el.matches('[role=combobox]'))
		)
			recent = el;
	}
	const recovery = $derived.by(() => {
		if (!locked || !editor.current || (!sheet?.active && !editor.unsaved)) return null;
		if (terms) return terms.value.text;
		const at = sheet?.path ?? editor.selected;
		if (at === 'page') return null;
		return recoverText(
			shown,
			at,
			selected,
			recent?.isConnected ? recent.value : null,
			sheet?.originBlock ?? editor.savedBlock
		);
	});

	const errorBlock = $derived.by(() => {
		for (const { place } of editor.diagnostics) {
			if (place && blockAt(shown, place.block)?.body.type === 'typst_code') return place.block;
		}
		return null;
	});

	function openErrorBlock() {
		if (!errorBlock) return;
		const path = errorBlock;
		editor.transition(
			() => {
				editor.select(path);
				showProperties();
			},
			{ template: shown, path }
		);
	}

	const PANES: { value: Pane; label: string }[] = [
		{ value: 'blocks', label: t.blocks },
		{ value: 'properties', label: t.properties },
		{ value: 'preview', label: t.preview }
	];
</script>

<div
	class="editor"
	class:coding
	class:compact
	class:desktop
	class:widePanels={desktop && propertiesOpen && blocksOpen}
>
	<header class="head">
		<div class="title">
			<Button
				variant="ghost"
				size="sm"
				icon={ArrowLeft}
				href={resolve('settings/documents')}
				aria-label={ru.settings.documents}
			>
				{#if !compact}{ru.settings.documents}{/if}
			</Button>
			<h1>{t.title}</h1>
			<p class="meta">
				<span>{editor.isStandard ? t.standard : t.custom}</span>
				{#if !sheet?.active}<SaveIndicator editor={editor.status} />{/if}
			</p>
			{#if desktop}
				<div class="panels">
					<Button
						size="sm"
						icon={PanelLeft}
						aria-expanded={blocksOpen}
						aria-controls={uid + '-blocks'}
						onclick={() => (blocksOpen = !blocksOpen)}>{t.blocks}</Button
					>
					<Button
						size="sm"
						icon={PanelRight}
						aria-expanded={propertiesOpen}
						aria-controls={uid + '-props'}
						onclick={() => (propertiesOpen = !propertiesOpen)}>{t.properties}</Button
					>
				</div>
			{/if}
		</div>
		<div class="tools" inert={locked || busy}>
			<div class="pick" class:act={!!sheet}>
				<Select label={ru.print.document} items={kindItems} bind:value={() => kind, chooseKind} />
			</div>
			{#if withOrder}
				<div class="pick">
					<Combobox
						label={t.sampleOrder}
						items={orders.items}
						filter={false}
						bind:value={() => orders.text, orders.setText}
						onselect={chooseOrder}
						onblur={orders.leave}
					/>
				</div>
			{/if}
			<div class="actions">
				<IconButton
					label={t.undo}
					icon={Undo2}
					shortcut={workspaceKeys.value.undo}
					variant="secondary"
					disabled={!editor.canUndo}
					onclick={undo}
				/>
				<IconButton
					label={t.redo}
					icon={Redo2}
					variant="secondary"
					disabled={!editor.canRedo}
					onclick={redo}
				/>
				<TemplateFileMenu
					bind:this={fileMenu}
					{editor}
					compact={iconFile}
					{orderId}
					onmisfit={(m) => (misfit = m)}
				/>
				{#if sheet}
					{@const disabled = !allowMargins || !info || !fields}
					<div class="margin-toggle">
						{#if compact}
							<IconButton
								label={t.sheetMargins}
								icon={Ruler}
								variant="secondary"
								aria-expanded={showMargins}
								aria-controls={uid + '-margins'}
								{disabled}
								onclick={toggleMargins}
							/>
						{:else}
							<Button
								icon={Ruler}
								iconEnd={ChevronDown}
								aria-expanded={showMargins}
								aria-controls={uid + '-margins'}
								{disabled}
								onclick={toggleMargins}>{t.sheetMargins}</Button
							>
						{/if}
					</div>
				{/if}
				{#if presetItems.length > 0}
					<DropdownMenu items={presetItems} label={t.presets}>
						{#snippet trigger(props)}
							{#if iconPresets}
								<IconButton
									{...props}
									label={t.presets}
									icon={LayoutTemplate}
									variant="secondary"
								/>
							{:else}
								<Button {...props} icon={LayoutTemplate} iconEnd={ChevronDown}>{t.presets}</Button>
							{/if}
						{/snippet}
					</DropdownMenu>
				{/if}
				{#if iconReset}
					<IconButton
						label={t.reset}
						icon={RotateCcw}
						variant="secondary"
						disabled={!editor.canReset}
						onclick={() => editor.transition(() => editor.resetToStandard())}
					/>
				{:else}
					<Button
						icon={RotateCcw}
						disabled={!editor.canReset}
						onclick={() => editor.transition(() => editor.resetToStandard())}>{t.reset}</Button
					>
				{/if}
			</div>
		</div>
		{#if locked}
			<Callout tone="warning" title={t.noRight(ru.permissions.settings_manage.label)}>
				{#if editor.accessError}{ru.save.accessFailed(editor.accessError)}{/if}
				{#snippet actions()}
					<Button size="sm" busy={editor.checkingAccess} onclick={() => void editor.checkAccess()}
						>{ru.save.checkAccess}</Button
					>
				{/snippet}
			</Callout>
			{#if recovery !== null}<Textarea
					label={t.sheetCopy}
					readonly
					value={recovery}
					minRows={2}
					maxRows={5}
				/>{/if}
		{:else if infoError || fieldError}
			<Callout tone="danger"
				>{infoError ?? fieldError}
				{#snippet actions()}
					<Button size="sm" onclick={() => reload++}>{ru.common.retry}</Button>
				{/snippet}
			</Callout>
		{/if}
		{#if sheet}
			<!-- При сворачивании не теряем введённое неверное число и запрет записи. -->
			<div
				id={uid + '-margins'}
				bind:this={marginPane}
				hidden={!showMargins}
				inert={locked ||
					sheet.saving ||
					sheet.asking ||
					!!sheet.conflict ||
					!fields ||
					(!info && !sheet.active)}
			>
				{#if showMargins || (allowMargins && sheet.active)}
					<SheetMargins {editor} draft={sheet} />
				{/if}
			</div>
			<SheetConfirmation draft={sheet} {orderId} {info} canEdit={editor.canEdit} />
		{/if}
		{#if editor.printWarning}
			<Callout tone="warning" title={t.printWarning}>
				{editor.printWarning}
				{#snippet actions()}
					{#if errorBlock}
						<Button size="sm" onclick={openErrorBlock}>{t.openErrorBlock}</Button>
					{/if}
				{/snippet}
			</Callout>
		{/if}
		{#if misfit}
			<Callout tone="warning" title={t.misfitFile}>
				<ul class="misfit">
					{#each misfit as message, i (i)}<li>{message}</li>{/each}
				</ul>
				{#snippet actions()}
					<Button size="sm" onclick={() => (misfit = null)}>{ru.common.close}</Button>
				{/snippet}
			</Callout>
		{/if}
		{#if editor.conflict}
			<Callout tone="warning" title={t.conflictTitle}>
				{t.conflictText}
				{#snippet actions()}
					<Button size="sm" onclick={() => editor.keepMine()}>{ru.order.keepMine}</Button>
					<Button size="sm" onclick={() => editor.takeTheirs()}>{ru.order.takeNew}</Button>
				{/snippet}
			</Callout>
		{/if}
		{#if display.narrow}
			<SegmentedControl label={t.panes} options={PANES} bind:value={pane} />
		{/if}
	</header>

	<div class="body">
		<section
			class="pane blocks"
			id={uid + '-blocks'}
			class:shown={desktop ? blocksOpen : pane === 'blocks'}
			aria-label={t.blocks}
			inert={locked || busy}
		>
			<BlockList bind:this={blockList} {editor} />
		</section>
		<section
			class="pane preview"
			bind:this={previewPane}
			oninputcapture={rememberField}
			class:shown={pane === 'preview'}
			aria-label={t.preview}
		>
			<TemplatePreview
				{kind}
				template={shown}
				draft={sheet}
				marginTarget={showMargins ? (sheet?.path ?? editor.selected) : undefined}
				onmoved={(...args) => blockList.movedOnSheet(...args)}
				onselect={sheet ? selectRegion : undefined}
				enabled={!locked && !busy && !!info && !!fields}
				onedit={sheet ? editRegion : undefined}
				{inline}
				{selected}
				revision={sheet?.revision}
				termsDraft={sheet?.terms}
				{orderId}
				onvalidate={(revision, valid, error) => {
					if (sheet) sheet.validate(revision, valid, error);
					else if (error) editor.refuse(error);
				}}
				ondiagnostics={(d) => (editor.diagnostics = d)}
			>
				{#snippet actions(region: EditorRegion, page: number)}
					{#if selectedName}
						<span class="selection" role="status">{selectedName}</span>
						{#if sheet && !sheet.active && (!desktop || !propertiesOpen)}
							<Button
								size="sm"
								onclick={() => (coding ? editRegion(region, sheet!.revision, page) : begin())}
								>{t.editSheet}</Button
							>
							{#if source?.mode === 'terms'}
								<Button size="sm" onclick={() => editRegion(region, sheet!.revision, page, true)}
									>{t.editSource}</Button
								>
							{/if}
							{#if source}
								<TermsButtons template={shown} part={source.part} row={source.row} />
							{/if}
						{/if}
					{/if}
				{/snippet}
			</TemplatePreview>
		</section>
		<section
			class="pane props"
			id={uid + '-props'}
			class:shown={desktop ? propertiesOpen : pane === 'properties'}
			aria-label={t.properties}
			bind:this={propertyPane}
			oninputcapture={rememberField}
			inert={locked || busy || sheet?.mode === 'file' || (!!sheet && !fields)}
		>
			{#if sheet && !sheet.active && info && editor.selected !== 'page'}
				<div class="begin">
					<Button size="sm" onclick={begin}>{t.editSheet}</Button>
					<span>{t.sheetHelp}</span>
				</div>
			{/if}
			{#if terms && sheet}
				{@const draft = sheet}
				{@const current = terms}
				<div class="contract">
					<Textarea
						label={termsLabel}
						minRows={5}
						maxRows={14}
						bind:value={
							() => current.value.text,
							(text) => draft.stageTerms({ ...current, value: { ...current.value, text } })
						}
					/>
					<Switch
						label={ru.settings.termsFormatted(termsLabel)}
						bind:checked={
							() => current.value.formatted,
							(formatted) =>
								draft.stageTerms({ ...current, value: { ...current.value, formatted } })
						}
					/>
				</div>
			{:else}
				{#key sheet?.active}
					<Properties editor={properties} />
				{/key}
			{/if}
		</section>
	</div>
</div>

<style>
	.contract {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.editor {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		box-sizing: border-box;
		height: 100%;
		padding: var(--space-3) var(--space-4) 0;
	}
	.head {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.title {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1-5);
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-3);
	}
	.misfit {
		margin: 0;
		padding-inline-start: var(--space-4);
	}
	.pick {
		width: 16rem;
		max-width: 100%;
	}
	.actions,
	.panels {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	.panels {
		margin-inline-start: auto;
	}
	.margin-toggle {
		display: flex;
	}
	.margin-toggle :global([aria-expanded='true']),
	.panels :global([aria-expanded='true']) {
		background: var(--accent-soft);
		border-color: var(--accent);
		color: var(--accent-text);
	}
	.selection {
		font-weight: 500;
		color: var(--accent-text);
	}
	.desktop .tools,
	.compact,
	.compact .tools,
	.compact .head {
		gap: var(--space-2);
	}
	.desktop .actions,
	.compact .actions {
		gap: var(--space-1-5);
	}
	.desktop .pick + .pick {
		flex: 1 0 9rem;
		max-width: 16rem;
		min-width: 0;
	}
	.compact {
		padding-top: var(--space-2);
	}
	@media (pointer: coarse) {
		.pick.act,
		.compact .pick {
			width: 17rem;
		}
		.desktop .pick + .pick {
			flex-basis: 8rem;
		}
		.desktop .actions {
			gap: var(--space-1);
		}
	}
	.compact .title {
		gap: var(--space-1) var(--space-2);
	}
	/* Wide: the blocks, the preview, the properties side by side, each scrolled on its own. */
	.body {
		display: grid;
		flex: 1;
		grid-template-columns: 16.25rem minmax(0, 1fr) 20rem;
		grid-template-areas: 'blocks preview props';
		gap: var(--space-4);
		min-height: 0;
	}
	.pane {
		min-width: 0;
		min-height: 0;
		overflow-y: auto;
		padding-bottom: var(--space-4);
	}
	.blocks {
		grid-area: blocks;
	}
	.preview {
		grid-area: preview;
		padding-inline: var(--space-1);
	}
	.props {
		grid-area: props;
	}
	.begin {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	/* Wide with a code block chosen: the code as wide as the preview. */
	:global([data-width='lg']) .coding .body,
	:global([data-width='xl']) .coding .body {
		grid-template-columns: 16.25rem minmax(0, 1fr) minmax(0, 1fr);
	}
	/* Medium: the properties under the blocks, the preview beside them. */
	:global([data-width='md']) .body {
		grid-template-columns: 18.75rem minmax(0, 1fr);
		grid-template-rows: minmax(0, 1fr) minmax(0, 1fr);
		grid-template-areas:
			'blocks preview'
			'props preview';
	}
	/* На широком экране панели освобождают место вместе со своими отступами. */
	.desktop .body {
		display: flex;
	}
	.desktop .blocks {
		flex: 0 0 16.25rem;
	}
	.desktop .props {
		flex: 0 0 20rem;
	}
	.desktop.coding .props,
	.desktop .preview {
		flex: 1;
	}
	.desktop .preview {
		box-sizing: border-box;
		padding-bottom: var(--space-1);
	}
	.desktop .blocks:not(.shown),
	.desktop .props:not(.shown) {
		display: none;
	}
	:global([data-width='md']) .widePanels .body {
		display: grid;
	}
	/* Narrow: one part at a time, chosen above; the page scrolls as a whole. */
	:global([data-width='sm']) .editor,
	:global([data-width='xs']) .editor {
		height: auto;
	}
	:global([data-width='sm']) .body,
	:global([data-width='xs']) .body {
		display: block;
	}
	:global([data-width='sm']) .pane:not(.shown),
	:global([data-width='xs']) .pane:not(.shown) {
		display: none;
	}
	:global([data-width='sm']) .pane,
	:global([data-width='xs']) .pane {
		overflow: visible;
	}
	:global([data-width='xs']) .editor {
		padding-inline: var(--space-3);
	}
	:global([data-width='xs']) .pick {
		width: 100%;
	}
</style>
