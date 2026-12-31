// The template editor's model (plan 7.1): the template shown, its undo history and the block chosen,
// saved by itself over the shared record editor — one queue of writes, the version, the conflict. The
// history is the truth of the screen: every step, an undo too, goes to the server as the whole model.
import type { Block } from '$api/Block';
import type { CodeDiagnostic } from '$api/CodeDiagnostic';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentTemplate } from '$api/DocumentTemplate';
import type { DocumentTermsInfo } from '$api/DocumentTermsInfo';
import type { ErrorField } from '$api/ErrorField';
import type { FirmLink } from '$api/FirmLink';
import type { Template } from '$api/Template';
import type { TemplatePreset } from '$api/TemplatePreset';
import { SvelteSet } from 'svelte/reactivity';
import { ApiError, errorReason } from '#lib/api/client.js';
import { getTemplate, saveTemplate } from '#lib/api/document-templates.js';
import {
	createEntityEditor,
	type Conflict,
	type SaveStatus
} from '#lib/app/entity-editor.svelte.js';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { formatMm } from '#lib/print/settings.svelte.js';
import { sameValue } from '#lib/orders/merge.js';
import { uncertainWrite } from '#lib/orders/write-context.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createHistory } from './history.svelte.js';
import { blockAt, type BlockPath, type Selection } from './ops.js';
import { createSheetDraft, type SheetDraft } from './sheet-draft.svelte.js';
import type { SheetPart } from './sheet-geometry.js';
import { linkName, qrSource } from './qr.js';

const t = ru.templates;

export interface TemplateEditorApi {
	getTemplate: (kind: DocumentKind) => Promise<DocumentTemplate>;
	saveTemplate: (
		kind: DocumentKind,
		template: Template,
		version: number
	) => Promise<DocumentTemplate>;
}

export interface TemplateEditorOptions {
	api?: TemplateEditorApi;
	delayMs?: number;
	termsInfo?: DocumentTermsInfo | null;
	can?: () => boolean;
	refreshAccess?: () => Promise<void>;
	current?: () => boolean;
}

export interface TemplateEditor {
	readonly kind: DocumentKind;
	/** До окончания чтения значка в модели ещё хранится прежний рисунок. */
	readonly pendingIcons: SvelteSet<symbol>;
	readonly version: number;
	readonly current: boolean;
	readonly sheet: SheetDraft | null;
	readonly canEdit: boolean;
	readonly checkingAccess: boolean;
	readonly accessError: string | null;
	refuse(error: unknown): void;
	checkAccess(): Promise<void>;
	saveDraft(next: Template, expectedVersion: number): Promise<void>;
	/** Закончить правку перед действием, которое меняет модель или выбранный элемент. */
	transition(action: () => void, target?: { template: Template; path?: BlockPath }): void;
	/** The template as the screen shows it: the current step of the history. */
	readonly template: Template;
	readonly standard: Template;
	readonly isStandard: boolean;
	readonly canReset: boolean;
	readonly printWarning: string | null;
	/** The chosen item; a block that is gone (an undo took it) leaves «Страница». */
	readonly selected: Selection;
	/** Для сравнения ввода в обычных свойствах с последней сохранённой версией. */
	readonly savedBlock: Block | undefined;
	readonly selectedPart: SheetPart | null;
	select(s: Selection, part?: SheetPart | null): void;
	/**
	 * Набор текста с одним mergeKey объединяется в шаг истории. Для новой модели
	 * указываем новую позицию выбранной части, null при удалении или замене всего
	 * шаблона. По умолчанию позиция не меняется. Равная модель не требует записи.
	 */
	edit(next: Template, mergeKey?: string, part?: SheetPart | null): void;
	undo(): void;
	redo(): void;
	readonly canUndo: boolean;
	readonly canRedo: boolean;
	/** = `edit(standard)`: an ordinary step, it can be undone. */
	resetToStandard(): void;
	/** The ready variants of this document (`DocumentTemplate.presets`), as the server gave them. */
	readonly presets: readonly TemplatePreset[];
	/** = `resetToStandard` for a ready variant: the template is replaced in one step that can be undone. */
	applyPreset(template: Template): void;
	/**
	 * The errors of own Typst code in the newest preview, set by the preview: those of a refused model
	 * (a 422), none after any other answer. Replaced as a whole, never changed in place.
	 */
	diagnostics: readonly CodeDiagnostic[];
	/** For the save indicator; «Отбросить мои правки» there shows the saved template again. */
	readonly status: SaveStatus;
	/** Own model and the one saved elsewhere meanwhile; null without a conflict. */
	readonly conflict: Conflict<Template> | null;
	/** «Оставить моё»: own model goes over the newer version. */
	keepMine(): void;
	/** «Взять новое»: the template saved elsewhere is shown, a step that can be undone. */
	takeTheirs(): void;
	/** Own changes not on the server: waiting, being sent, failed, or disputed. */
	readonly unsaved: boolean;
	flush(): Promise<boolean>;
	leave(ask: () => Promise<boolean>): Promise<boolean>;
	dispose(): void;
}

const DEFAULT_API: TemplateEditorApi = { getTemplate, saveTemplate };

/** A save no retry can help: no right to edit; a model the server does not take until it is fixed. */
function lostText(e: ApiError | null): string | null {
	if (e?.code === 'forbidden') return e.message;
	if (e?.code === 'validation') return t.invalid;
	return null;
}

export function createTemplateEditor(
	initial: DocumentTemplate,
	opts: TemplateEditorOptions = {}
): TemplateEditor {
	const api = opts.api ?? DEFAULT_API;
	const kind = initial.kind;
	const epoch = sessionEpoch();
	let disposed = false;
	let savingDraft = false;
	let uncertainVersion: number | null = null;
	let sentRevision: number | null = null;
	let sheet: SheetDraft | null = null;
	let denied = $state.raw<ApiError | null>(null);
	let refusedWrite = $state.raw<ApiError | null>(null);
	let checkingAccess = $state(false);
	let accessError = $state<string | null>(null);
	const current = () => !disposed && epoch === sessionEpoch() && (opts.current?.() ?? true);
	const stillSending = () => sentRevision === null || sentRevision === sheet?.revision;
	const canEdit = () => current() && !denied && (opts.can?.() ?? true);
	const editable = () => canEdit() && !savingDraft && !sheet?.active && !sheet?.starting;
	const makeHistory = (template: Template) =>
		createHistory<Template>(template, { limit: 100, mergeMs: 1000 });
	let history = $state.raw(makeHistory(initial.template));
	// В каждом шаге хранится выбранная часть именно этой модели. Порядок
	// строк у предыдущего шага может отличаться даже при том же пути блока.
	type Choice = { block: Selection; part: SheetPart | null };
	const initialChoice: Choice = { block: 'page', part: null };
	let chosen = $state.raw<Choice>(initialChoice);
	const selections = new WeakMap<Template, Choice>();
	selections.set(initial.template, initialChoice);
	function choose(block: Selection, part: SheetPart | null = null) {
		chosen = { block, part: block === 'page' ? null : part };
		selections.set(history.current, chosen);
	}
	let diagnostics = $state.raw<readonly CodeDiagnostic[]>([]);

	/** The answer to the last write of this editor; every other record that arrives was read from the server. */
	let ownAnswer: DocumentTemplate | null = null;

	async function checkAccess() {
		if (!current() || checkingAccess || !opts.refreshAccess) return;
		const refusal = denied;
		checkingAccess = true;
		accessError = null;
		try {
			await opts.refreshAccess();
			if (current() && refusal === denied) denied = null;
		} catch (e) {
			if (current()) accessError = errorReason(e);
		} finally {
			checkingAccess = false;
		}
	}

	function refuse(e: unknown) {
		if (current() && e instanceof ApiError && e.status === 403 && !denied) {
			denied = e;
			void checkAccess();
		}
	}

	function requireAccess() {
		if (!canEdit()) throw denied ?? new ApiError(403, 'forbidden', ru.settings.readOnly, null);
	}

	const ed = createEntityEditor<DocumentTemplate, 'template'>({
		initial,
		fields: ['template'],
		load: () => {
			requireAccess();
			return api.getTemplate(kind);
		},
		save: async (patch, version) => {
			// Таймер, flush при уходе и завершение сеанса не повторяют отказанный PUT.
			if (refusedWrite) throw refusedWrite;
			try {
				requireAccess();
				const r = await api.saveTemplate(kind, patch.template!, version);
				ownAnswer = r;
				return r;
			} catch (e) {
				if (e instanceof ApiError && e.status === 403) refusedWrite = e;
				refuse(e);
				throw e;
			}
		},
		emit: catchUp,
		lostText,
		delayMs: opts.delayMs
	});

	const owns = () => 'template' in ed.autosave.pending;
	const damaged = $derived(!ed.record.custom && ed.record.print_warning !== null);

	/** The model to the server; one equal to the saved template is nothing to send. */
	function send(next: Template, typing: boolean) {
		refusedWrite = null;
		if (sameValue(next, ed.record.template)) {
			// Back to what the other computer saved: the dispute is over, theirs is ours.
			if (ed.conflicts.has('template')) ed.take('template');
			else {
				ed.autosave.discard('template');
				// A failed write of what is gone is no failure any more: with nothing left to send the
				// retry only clears the error, «Не сохранено» and the reason with it.
				ed.autosave.retry();
			}
			return;
		}
		if (typing) ed.autosave.edit('template', next);
		else ed.autosave.commit('template', next);
	}

	/**
	 * An answer of the server. To a write of this editor: if the model went back to the saved one (an
	 * undo) while the write was on its way, it has landed after all and the model shown goes again; an
	 * answer to a write still own (its value as the server keeps it) changes nothing, the next edit goes
	 * over it. A record read again after a conflict is taken as it is: what is shown follows it, nothing
	 * is written over a version saved elsewhere.
	 */
	function catchUp(r: DocumentTemplate) {
		if (!current() || !stillSending() || ed.conflicts.size > 0 || owns()) return;
		uncertainVersion = null;
		if (savingDraft) {
			// run публикует и ответ PUT, и чтение после 409. Только первое — шаг
			// истории. После чужой правки старый Undo не должен переписать её.
			if (r === draftAnswer) follow(r.template);
			else {
				const { block } = chosen;
				const changed =
					block !== 'page' &&
					!sameValue(blockAt(history.current, block), blockAt(r.template, block));
				history = makeHistory(r.template);
				choose(changed ? 'page' : block);
			}
			return;
		}
		if (r !== ownAnswer) follow(r.template);
		else if (!sameValue(history.current, r.template))
			ed.autosave.commit('template', history.current);
	}

	let draftAnswer: DocumentTemplate | null = null;

	async function saveDraft(next: Template, expectedVersion: number) {
		requireAccess();
		if (savingDraft || ed.unsaved || expectedVersion !== ed.record.version)
			throw new ApiError(409, 'conflict', t.conflictTitle, null);
		// Файл заменяет весь бланк. Даже при совпадении с экраном в мастерской
		// могла появиться другая версия. После потери ответа тоже нужен PUT.
		// При совпадении с сохранённой моделью Core не создаёт новую версию.
		const verify = sheet?.mode === 'file' || uncertainVersion === expectedVersion;
		if (!verify && sameValue(next, history.current)) return;
		const snapshot = structuredClone(next);
		savingDraft = true;
		sentRevision = sheet?.active ? sheet.revision : null;
		try {
			await ed.run(
				async (version) => {
					if (!stillSending()) throw new Error(ru.api.failed);
					requireAccess();
					const answer = await api.saveTemplate(kind, snapshot, version);
					draftAnswer = answer;
					return answer;
				},
				{ expectedVersion }
			);
		} catch (e) {
			if (stillSending()) {
				if (uncertainWrite(e)) uncertainVersion = expectedVersion;
				refuse(e);
			}
			throw e;
		} finally {
			sentRevision = null;
			savingDraft = false;
			draftAnswer = null;
		}
	}

	/** The model becomes the saved one (taken from elsewhere, own changes dropped): a step to undo. */
	function follow(saved: Template) {
		if (!sameValue(history.current, saved)) push(saved);
	}

	function push(next: Template, mergeKey?: string, part: SheetPart | null = null) {
		// Один и тот же готовый вариант можно применить повторно. У каждого шага свой выбор.
		history.push(selections.has(next) ? { ...next } : next, mergeKey);
		choose(chosen.block, part);
	}

	function restore(step: Template | undefined) {
		if (step === undefined) return;
		chosen = selections.get(step) ?? initialChoice;
		send(step, false);
	}

	function edit(next: Template, mergeKey?: string, part: SheetPart | null = chosen.part) {
		if (!editable()) return;
		if (sameValue(next, history.current)) {
			// Перестановка двух одинаковых строк меняет только выбор.
			if (part !== chosen.part) choose(chosen.block, part);
			return;
		}
		push(next, mergeKey, part);
		send(next, mergeKey !== undefined);
	}

	const status: SaveStatus = {
		get saveState() {
			return ed.saveState;
		},
		get lost() {
			return refusedWrite && canEdit() ? null : ed.lost;
		},
		autosave: {
			get error() {
				return ed.autosave.error;
			},
			retry() {
				if (!canEdit()) return;
				refusedWrite = null;
				ed.autosave.retry();
			}
		},
		drop() {
			refusedWrite = null;
			ed.drop();
			follow(ed.record.template);
		}
	};

	const editor: TemplateEditor = {
		kind,
		pendingIcons: new SvelteSet(),
		get current() {
			return current();
		},
		get canEdit() {
			return canEdit();
		},
		get checkingAccess() {
			return checkingAccess;
		},
		get accessError() {
			return accessError;
		},
		get version() {
			return ed.record.version;
		},
		get sheet() {
			return sheet;
		},
		checkAccess,
		refuse,
		saveDraft,
		transition(action, target) {
			if (sheet?.saving) return;
			// После обычной отмены можно выбрать другой неизменённый блок.
			// После смены основания или для перестановки сверяем весь список.
			const base =
				sheet?.baseVersion === ed.record.version && sheet.template === target?.template
					? history.current
					: null;
			const proceed = () => {
				if (!editable()) return;
				if (target && !sameValue(target.template, history.current)) {
					const at = target.path;
					const block = at && blockAt(target.template, at);
					if (base !== history.current || !at || !block || !sameValue(block, blockAt(base, at))) {
						toast.show({ message: t.sheetListChanged });
						return;
					}
				}
				action();
			};
			if (sheet?.active || sheet?.starting) {
				void sheet.leave().then((ok) => {
					if (ok) proceed();
				});
			} else proceed();
		},
		get template() {
			return history.current;
		},
		get standard() {
			return ed.record.standard;
		},
		get isStandard() {
			return sameValue(history.current, ed.record.standard);
		},
		get canReset() {
			return damaged || !this.isStandard;
		},
		get printWarning() {
			return ed.record.print_warning;
		},
		get selected() {
			if (sheet?.mode === 'file') return 'page';
			const { block } = chosen;
			return block !== 'page' && blockAt(history.current, block) === undefined ? 'page' : block;
		},
		get savedBlock() {
			const at = this.selected;
			return current() && at !== 'page' ? blockAt(ed.record.template, at) : undefined;
		},
		get selectedPart() {
			return chosen.part;
		},
		select(s, part) {
			if (editable()) choose(s, part);
		},
		edit,
		undo() {
			if (editable()) restore(history.undo());
		},
		redo() {
			if (editable()) restore(history.redo());
		},
		get canUndo() {
			return history.canUndo;
		},
		get canRedo() {
			return history.canRedo;
		},
		resetToStandard() {
			if (!editable()) return;
			edit(ed.record.standard, undefined, null);
			// Повреждённая запись уже выглядит стандартной, но её нужно заменить на сервере.
			if (damaged) ed.autosave.commit('template', ed.record.standard);
		},
		get presets() {
			return ed.record.presets;
		},
		applyPreset(template) {
			edit(template, undefined, null);
		},
		get diagnostics() {
			return diagnostics;
		},
		set diagnostics(d) {
			diagnostics = d;
		},
		status,
		get conflict() {
			return ed.conflicts.get('template') ?? null;
		},
		keepMine() {
			ed.keep('template');
		},
		takeTheirs() {
			ed.take('template');
			follow(ed.record.template);
		},
		get unsaved() {
			return ed.unsaved;
		},
		flush: () => ed.flush(),
		leave: (ask) => ed.leave(ask),
		dispose() {
			disposed = true;
			sheet?.dispose();
			ed.dispose();
		}
	};
	if (opts.termsInfo && opts.termsInfo.file_version >= 7 && kind.endsWith('_act'))
		sheet = createSheetDraft(editor);
	return editor;
}

/** Why own changes of the template are not saved: the failed save, or a conflict waiting for a choice. */
export function unsavedText(ed: TemplateEditor): string {
	const reason =
		ed.conflict !== null
			? t.conflictTitle
			: (ed.status.lost ?? ed.status.autosave.error?.message ?? ru.api.failed);
	return t.unsaved(reason);
}

/** An editor no longer shown: what is left is saved, a failure is told, then it stops. */
export function closeTemplateEditor(ed: TemplateEditor): void {
	ed.sheet?.dispose();
	void ed
		.flush()
		.then((ok) => {
			if (!ok && ed.current) toast.show({ message: unsavedText(ed), tone: 'danger' });
		})
		.finally(() => ed.dispose());
}

/** The longest start of a text in the list of blocks. */
const LABEL_TEXT = 40;

/** The first line of a text, cut at a word with «…» when it is long. */
function start(text: string): string {
	const line = text.replace(/\s+/g, ' ').trim();
	if (line.length <= LABEL_TEXT) return line;
	const cut = line.slice(0, LABEL_TEXT);
	const word = cut.lastIndexOf(' ');
	return `${(word > 0 ? cut.slice(0, word) : cut).replace(/[\s,.;:—-]+$/, '')}…`;
}

/** A row of the list of blocks: the type and what tells it from others, «Текст · Акт приёма №…». */
export function blockLabel(block: Block, links: readonly FirmLink[] = []): string {
	const b = block.body;
	const type = t.blockTypes[b.type];
	let detail = '';
	if (b.type === 'text') detail = start(b.text);
	else if (b.type === 'fields') detail = start(b.rows.map((r) => r.label).join(', '));
	else if (b.type === 'signatures') detail = start([b.left, b.right].filter(Boolean).join(' / '));
	else if (b.type === 'spacer') detail = `${formatMm(b.mm)} ${t.mmUnit}`;
	else if (b.type === 'typst_code')
		detail = start(
			b.code.split('\n').find((l) => l.trim() !== '' && !l.trim().startsWith('//')) ?? ''
		);
	else if (b.type === 'columns') detail = String(b.columns.length);
	else if (b.type === 'qr') {
		const id = qrSource(b.link);
		detail = id === null ? start(b.link) : (links.find((l) => l.id === id)?.name ?? linkName(id));
	}
	return detail ? `${type} · ${detail}` : type;
}

/** The place of a field error of the server (`blocks.2.columns.1.0.text`) as a path of the model. */
function pathOf(field: string): BlockPath | null {
	const m = /^blocks\.(\d+)(?:\.columns\.(\d+)\.(\d+))?/.exec(field);
	if (!m) return null;
	return m[2] === undefined ? [Number(m[1])] : [Number(m[1]), Number(m[2]), Number(m[3])];
}

/** What Typst says of an error of own code, with its hints: «message — hint — hint». */
export const diagnosticText = (d: CodeDiagnostic): string => [d.message, ...d.hints].join(' — ');

/** An error of own code over the preview: «Typst-код · … · строка 2, знак 5: message — hint». */
function codeErrorLine(d: CodeDiagnostic, template: Template): string {
	if (d.place === null) return diagnosticText(d);
	const block = blockAt(template, d.place.block);
	return t.codeError(
		block ? blockLabel(block) : t.blockTypes.typst_code,
		d.place.line,
		d.place.column,
		diagnosticText(d)
	);
}

/**
 * The mistakes of a model the server did not take (a 422), each with what it is about. The errors of
 * own code come first, each with its line; the fields that only mark their blocks are not repeated.
 */
export function templateErrors(e: unknown, template: Template): string[] {
	if (!(e instanceof ApiError) || e.code !== 'validation') return [];
	const diagnostics = e.body?.diagnostics ?? [];
	const fields = (e.body?.fields ?? []).filter(
		(f) => diagnostics.length === 0 || f.code !== 'typst_error'
	);
	const code = diagnostics.map((d) => codeErrorLine(d, template));
	if (code.length === 0 && fields.length === 0) return [e.message];
	return [...code, ...fieldErrors(e, fields, template)];
}

/** The field errors of a refused model, each with the block or the setting it is about. */
function fieldErrors(e: ApiError, fields: readonly ErrorField[], template: Template): string[] {
	return fields.map((f) => {
		const message = f.message || e.message;
		const path = pathOf(f.field);
		const block = path && blockAt(template, path);
		const where = block
			? blockLabel(block)
			: f.field.startsWith('page')
				? t.page
				: f.field === 'layout'
					? t.layout
					: f.field === 'font_size_pt'
						? t.fontSize
						: null;
		return where ? `${where}: ${message}` : message;
	});
}
