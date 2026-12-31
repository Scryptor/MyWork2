import { SvelteSet } from 'svelte/reactivity';
import type { Block } from '$api/Block';
import type { Template } from '$api/Template';
import type { TermsDraft } from '$api/TermsDraft';
import type { TermsGroup } from '$api/TermsGroup';
import type { TermsValue } from '$api/TermsValue';
import { getSettings } from '#lib/api/catalogs.js';
import { errorReason } from '#lib/api/client.js';
import { trackQueue } from '#lib/app/session-reset.js';
import { sameValue } from '#lib/orders/merge.js';
import { createDocumentTerms } from '#lib/settings/document-terms.svelte.js';
import { termsValue } from '#lib/settings/terms-patch.js';
import type { SheetPart } from './sheet-geometry.js';
import type { TemplateEditor } from './editor.svelte.js';
import { blockAt, type BlockPath } from './ops.js';

type Decision = 'save' | 'discard' | 'stay';
type Question = { resolve: (answer: Decision) => void; onStay?: () => void };
type Conflict =
	{ mode: 'template'; version: number; theirs: Template } | { mode: 'terms'; theirs: TermsValue };
type BlockEdit = {
	originPath: BlockPath;
	originBlock: Block;
	shiftOrigin?: { left: number; right: number };
	temporaryBand: number | null;
	path: BlockPath;
	part: SheetPart | null;
} & (
	| { mode: 'template' }
	| {
			mode: 'terms';
			group: TermsGroup;
			initial: TermsValue;
			contract: ReturnType<typeof createDocumentTerms>;
	  }
);

// Для полей страницы и импорта файла не требуется ни одного блока.
type Operation = {
	baseVersion: number;
	version: number;
	template: Template;
} & (
	| BlockEdit
	| {
			mode: 'file' | 'page';
			path: null;
			part: null;
			originPath?: never;
			originBlock?: never;
			temporaryBand: null;
	  }
);

export type SheetDraft = ReturnType<typeof createSheetDraft>;
export const SHEET_CONTEXT = Symbol('sheet-draft');

// Модель состоит из обычных объектов и массивов. Внешний код не должен
// изменить проверенный снимок в обход stage и проверки новой ревизии.
function freeze<T>(value: T): T {
	if (value && typeof value === 'object') {
		for (const part of Object.values(value)) freeze(part);
		Object.freeze(value);
	}
	return value;
}

/** Отдельная правка листа. В очередь записи и в историю не попадает ни один промежуточный шаг. */
export function createSheetDraft(editor: TemplateEditor) {
	let operation = $state.raw<Operation | null>(null);
	let starting = $state(false);
	let previousSave = $state.raw<{ initial: Template } | null>(null);
	let saving = $state(false);
	let revision = $state(0);
	let validatedRevision = $state<number | null>(null);
	let checking = $state(false);
	let error = $state<string | null>(null);
	let placementError = $state<string | null>(null);
	let conflict = $state.raw<Conflict | null>(null);
	let question = $state.raw<Question | null>(null);
	const invalid = new SvelteSet<symbol>();
	let disposed = false;
	let writing: Promise<boolean> | null = null;
	let abandon: (() => void) | null = null;
	const current = () => !disposed && editor.current;

	// Номер не обнуляется при Esc. Старый ответ не проверяет следующую правку того же блока.
	function invalidate() {
		revision++;
		validatedRevision = null;
		checking = false;
		placementError = null;
		error = null;
	}

	function clear() {
		decide('stay');
		if (operation?.mode === 'terms') operation.contract.dispose();
		operation = null;
		previousSave = null;
		starting = false;
		conflict = null;
		invalid.clear();
		invalidate();
	}

	function snapshot(template: Template, version: number) {
		return {
			baseVersion: version,
			version,
			template: freeze(structuredClone(template)),
			temporaryBand: null
		};
	}
	function snapshotBlock(
		template: Template,
		version: number,
		path: BlockPath,
		part: SheetPart | null
	) {
		const base = snapshot(template, version);
		const at = Object.freeze([...path]);
		return { ...base, originPath: at, originBlock: blockAt(base.template, at)!, path: at, part };
	}

	// Число уже набрано, когда начинается правка. Удерживаем его в общей
	// операции на время записи предыдущей версии, в том числе при уходе со страницы.
	function beginMargins(path: BlockPath | null) {
		if (!current() || !editor.canEdit || starting || saving || operation)
			return Promise.resolve(false);
		const initial = editor.template;
		if (path && !blockAt(initial, path)) return Promise.resolve(false);
		const part = sameValue(editor.selected, path) ? editor.selectedPart : null;
		operation = path
			? { ...snapshotBlock(initial, editor.version, path, part), mode: 'template' }
			: { ...snapshot(initial, editor.version), mode: 'page', path: null, part: null };
		previousSave = { initial };
		invalidate();
		return finishPreviousSave(false);
	}
	async function finishPreviousSave(retry: boolean) {
		const before = previousSave;
		if (!before || starting || !current() || !editor.canEdit) return false;
		starting = true;
		try {
			// После отказа в доступе повтор возможен только по явной команде.
			if (retry) editor.status.autosave.retry();
			const ready = await editor.flush();
			if (
				!current() ||
				!operation ||
				previousSave !== before ||
				!ready ||
				editor.unsaved ||
				!editor.canEdit
			)
				return false;
			starting = false;
			previousSave = null;
			if (editor.template !== before.initial) {
				conflict = { mode: 'template', version: editor.version, theirs: editor.template };
				return false;
			}
			if (operation.version !== editor.version)
				operation = { ...operation, baseVersion: editor.version, version: editor.version };
			return true;
		} catch (e) {
			if (current() && previousSave === before) editor.refuse(e);
			return false;
		} finally {
			if (previousSave === before) starting = false;
		}
	}

	async function begin(
		path: BlockPath,
		group?: TermsGroup,
		waitForInfo?: () => Promise<boolean>
	): Promise<boolean> {
		if (!current() || !editor.canEdit || starting || saving || operation) return false;
		const template = editor.template;
		const at = [...path];
		const part = sameValue(editor.selected, path) ? editor.selectedPart : null;
		const target = blockAt(template, at);
		if (!target || (group && target.body.type === 'typst_code')) return false;
		starting = true;
		invalidate();
		const mine = revision;
		const ready = () =>
			current() &&
			mine === revision &&
			editor.canEdit &&
			editor.template === template &&
			!editor.unsaved;
		try {
			if (!(await editor.flush()) || !ready()) return false;
			const version = editor.version;
			// После сохранения выражения обновляется список связанных бланков.
			// Ожидание относится к этой же отменяемой операции.
			if (waitForInfo && (!(await waitForInfo()) || !ready() || version !== editor.version))
				return false;
			const block = snapshotBlock(template, version, at, part);
			if (group) {
				const initial = termsValue(group, await getSettings());
				if (!ready() || version !== editor.version) return false;
				operation = {
					...block,
					mode: 'terms',
					group,
					initial,
					contract: createDocumentTerms(group, initial)
				};
			} else {
				operation = { ...block, mode: 'template' };
			}
			invalidate();
			starting = false;
			return true;
		} catch (e) {
			if (current() && mine === revision) {
				error = errorReason(e);
				editor.refuse(e);
			}
			return false;
		} finally {
			if (mine === revision) starting = false;
		}
	}

	function previewFile(template: Template) {
		if (
			!current() ||
			!editor.canEdit ||
			editor.unsaved ||
			starting ||
			saving ||
			operation ||
			template.kind !== editor.kind
		)
			return false;
		operation = {
			mode: 'file',
			path: null,
			part: null,
			...snapshot(template, editor.version)
		};
		invalidate();
		return true;
	}

	const editable = () => current() && editor.canEdit && !saving && !question;
	function stage(
		next: Template,
		path?: BlockPath,
		part?: SheetPart | null,
		temporaryBand = operation?.temporaryBand ?? null
	) {
		if (!operation || !editable() || next.kind !== editor.kind) return;
		if (operation.mode === 'page') {
			operation = { ...operation, template: freeze(structuredClone(next)) };
			invalidate();
			return;
		}
		if (operation.mode !== 'template') return;
		// Только ввод боковых отступов меняет начало следующей серии сдвигов.
		// Перемещение и откат передают путь, даже если индекс остался прежним.
		let shiftOrigin = operation.shiftOrigin;
		if (!path) {
			const from = blockAt(operation.template, operation.path)?.print;
			const to = blockAt(next, operation.path)?.print;
			if (from?.left_mm !== to?.left_mm || from?.right_mm !== to?.right_mm)
				shiftOrigin = { left: to?.left_mm ?? 0, right: to?.right_mm ?? 0 };
		}
		operation = {
			...operation,
			shiftOrigin,
			template: freeze(structuredClone(next)),
			temporaryBand,
			path: path ? Object.freeze([...path]) : operation.path,
			part: part === undefined ? operation.part : part
		};
		invalidate();
	}

	function stageTerms(next: TermsDraft) {
		if (operation?.mode !== 'terms' || !editable() || next.group !== operation.group) return;
		// Браузер представляет CRLF и CR в textarea как LF. При возврате
		// к исходному тексту нужны его точные байты, включая пробелы и HTML.
		const text = operation.initial.text;
		operation.contract.preview(
			next.value.text === text.replace(/\r\n?/g, '\n') ? { ...next.value, text } : next.value
		);
		invalidate();
	}

	function validate(number: number, valid: boolean | 'pending', cause?: unknown) {
		if (!current() || number !== revision || saving) return;
		if (cause) {
			editor.refuse(cause);
			if (operation) error = errorReason(cause);
		} else if (operation) error = null;
		if (operation) {
			// Запрет подтверждения может быть итогом уже завершённой проверки.
			checking = valid === 'pending';
			validatedRevision = valid === true && editor.canEdit ? number : null;
		}
	}

	const canConfirm = () =>
		current() &&
		editor.canEdit &&
		operation !== null &&
		!previousSave &&
		!saving &&
		!conflict &&
		!invalid.size &&
		validatedRevision === revision &&
		operation.version === editor.version;

	async function write(op: Operation): Promise<boolean> {
		try {
			if (op.mode !== 'terms') {
				await editor.saveDraft(op.template, op.version);
			} else if (!(await op.contract.save())) {
				if (op.contract.conflict && current() && operation === op)
					conflict = { mode: 'terms', theirs: op.contract.conflict };
				throw op.contract.error;
			}
			if (!current() || operation !== op) return false;
			clear();
			if (op.mode !== 'terms') editor.select(op.path ?? 'page', op.part);
			return true;
		} catch (e) {
			if (!current() || operation !== op) return false;
			if (op.mode !== 'terms' && editor.version !== op.version) {
				conflict = { mode: 'template', version: editor.version, theirs: editor.template };
			}
			error = errorReason(e);
			if (op.mode === 'terms') editor.refuse(e);
			return false;
		}
	}

	function confirm(): Promise<boolean> {
		if (!operation || !canConfirm() || question) return Promise.resolve(false);
		saving = true;
		error = null;
		// Внутренний run после смены сеанса намеренно оставляет старое действие
		// без ответа. Уход и смена пароля в таком случае не должны ждать его.
		const ended = new Promise<boolean>((resolve) => {
			abandon = () => resolve(false);
		});
		writing = Promise.race([write(operation), ended]).finally(() => {
			saving = false;
			writing = null;
			abandon = null;
		});
		return writing;
	}

	/** Пользователь сравнил версии. Даже после его выбора нужен новый просмотр и явное ✓. */
	function keepMine() {
		if (!conflict || !operation || !editable()) return;
		if (conflict.mode === 'template' && operation.mode !== 'terms') {
			if (editor.version !== conflict.version) return;
			operation = { ...operation, version: conflict.version };
		} else if (conflict.mode === 'terms' && operation.mode === 'terms') {
			const next = createDocumentTerms(operation.group, conflict.theirs);
			next.preview(operation.contract.value);
			operation.contract.dispose();
			operation = { ...operation, initial: conflict.theirs, contract: next };
		} else return;
		conflict = null;
		invalidate();
	}

	function decide(answer: Decision) {
		const prompt = question;
		question = null;
		prompt?.resolve(answer);
	}

	async function leave(): Promise<boolean> {
		if (!current() || question) return false;
		if (saving) return writing ?? false;
		if (starting && !operation) clear();
		if (!operation) return true;
		// Пока открыт вопрос об уходе, stage не принимает результат чтения значка.
		if (editor.pendingIcons.size) return false;
		const before = revision;
		let prompt!: Question;
		const answer = await new Promise<Decision>((resolve) => {
			prompt = { resolve };
			question = prompt;
		});
		if (!current() || revision !== before) return false;
		if (answer === 'stay') {
			// Принудительная отмена тоже закрывает вопрос через stay, но меняет
			// операцию. Отложенный ответ относится только к исходной правке.
			prompt.onStay?.();
			return false;
		}
		if (answer === 'save') return confirm();
		clear();
		return true;
	}

	function discard() {
		abandon?.();
		clear();
	}

	// Выход и смена пароля ждут уже подтверждённую запись. Локальный ввод
	// разрешается отбросить явно, но settleQueues не является подтверждением.
	const untrack = trackQueue({
		beforeSessionEnd: leave,
		unsaved: () => !!operation,
		flush: async () => {
			if (starting && !operation) clear();
			return saving ? (writing ?? false) : !operation;
		},
		discard
	});

	return {
		get active() {
			return !!operation;
		},
		get starting() {
			return starting;
		},
		get saving() {
			return saving;
		},
		get mode() {
			return operation?.mode ?? null;
		},
		get path() {
			return operation?.path ?? null;
		},
		// Временная привязка относится к одному черновику, в шаблон не попадает.
		get originPath() {
			return operation?.originPath;
		},
		// Восстанавливаем исходные метки печати и все несохранённые строки
		// даже после перемещения блока или конфликта с другой версией.
		get originBlock() {
			return operation?.originBlock;
		},
		get shiftOrigin() {
			return operation?.mode === 'template' ? operation.shiftOrigin : undefined;
		},
		// Справка о договорах нужна для нового жеста. Пока она обновляется,
		// вёрстка уже может отклонить движение действующей ревизии.
		get canRecoverPosition() {
			return current() && editor.canEdit && operation?.mode === 'template' && !saving && !conflict;
		},
		get temporaryBand() {
			return operation?.temporaryBand ?? null;
		},
		get selectedPart() {
			return operation?.part ?? null;
		},
		// Исходная структура привязана к первой версии даже после «Оставить моё».
		get baseVersion() {
			return operation?.baseVersion ?? null;
		},
		get version() {
			return operation?.version ?? null;
		},
		get template() {
			return operation?.template ?? editor.template;
		},
		get terms(): TermsDraft | null {
			return operation?.mode === 'terms'
				? { group: operation.group, value: operation.contract.value }
				: null;
		},
		get revision() {
			return revision;
		},
		get checking() {
			return checking;
		},
		get validatedRevision() {
			return validatedRevision;
		},
		get error() {
			return error;
		},
		get placementError() {
			return current() && editor.canEdit && !saving ? placementError : null;
		},
		// Это уведомление об уже отменённом жесте. Оно не меняет ни
		// ревизию, ни разрешение на сохранение оставшейся правки.
		rejectPosition(message: string) {
			if ((!operation || operation.mode === 'template') && editable()) placementError = message;
		},
		dismissPosition() {
			placementError = null;
		},
		get conflict() {
			return conflict;
		},
		get invalid() {
			return invalid.size > 0;
		},
		get readingIcon() {
			return editor.pendingIcons.size > 0;
		},
		invalidField(id: symbol, wrong: boolean) {
			if (wrong && operation) invalid.add(id);
			else invalid.delete(id);
		},
		get canConfirm() {
			return canConfirm();
		},
		get asking() {
			return !!question;
		},
		deferUntilStay(restore: () => void) {
			if (!question) return false;
			question.onStay = restore;
			return true;
		},
		begin,
		beginPage: () => beginMargins(null),
		beginMargins,
		get awaitingSave() {
			return !!previousSave;
		},
		retrySave: () => finishPreviousSave(true),
		previewFile,
		stage,
		stageTerms,
		validate,
		confirm,
		keepMine,
		leave,
		decide,
		cancel() {
			if (!saving) clear();
		},
		dispose() {
			disposed = true;
			untrack();
			discard();
		}
	};
}
