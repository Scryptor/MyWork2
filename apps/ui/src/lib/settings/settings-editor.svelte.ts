import type { AppSettings } from '$api/AppSettings';
import type { SettingsPatch } from '$api/SettingsPatch';
import type { TermsGroup } from '$api/TermsGroup';
import { ApiError, errorReason } from '#lib/api/client.js';
import { trackQueue } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { createAutosave, trimmedOnly, type SaveState } from '#lib/orders/autosave.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { keptLinks } from './firm-links.js';
import { saveWithoutRejected } from './partial-save.js';
import { createTermsAutosave, type TermsAutosave } from './terms-autosave.svelte.js';
import { termsFields } from './terms-patch.js';

const t = ru.settings;

export type SettingsField = keyof SettingsPatch & keyof AppSettings;
// Исходную пару договора фиксируем сразу при первой правке, до фонового чтения.
type TypedField = Exclude<SettingsField, (typeof termsFields)[number][number]>;

/** Fields kept as a whole number: what is typed stays in `drafts` until the field is left. */
const INTEGER = /^\d+$/;

/** The field of a patch a path of the server belongs to: `firm_links.2.url` is `firm_links`. */
const fieldOfPath = (path: string) => path.split('.')[0];

/** What the server meant by a code in the list of links: the path says the row and the field. */
function linkMessage(path: string, code: string, fallback: string): string {
	const part = path.split('.')[2];
	if (code === 'too_long') return part === 'name' ? t.linkNameTooLong : t.linkTooLong;
	if (code === 'duplicate') return part === 'name' ? t.linkNameTaken : fallback;
	if (code === 'too_many') return t.linkTooMany;
	return fallback;
}

/** What the server meant by a code in a field, in words of this field. */
function fieldMessage(field: string, code: string, fallback: string): string {
	if (code === 'required') return t.required;
	if (code === 'out_of_range') {
		if (field === 'master_percent') return t.range(0, 100);
		if (field === 'diagnostics_overdue_days' || field === 'ready_stale_days')
			return t.range(1, 365);
		if (field === 'currency_symbol') return t.currencyLong;
	}
	if (code === 'not_a_link') return t.notALink;
	if (fieldOfPath(field) === 'firm_links') return linkMessage(field, code, fallback);
	if (code === 'invalid') {
		if (field === 'status_url') return t.statusUrlInvalid;
		if (field === 'timezone') return t.unknownTimezone;
		if (field === 'default_service_point_id') return t.unknownPoint;
	}
	return fallback;
}

export interface SettingsEditor {
	/** Without `settings_manage` the screen only shows the settings. */
	readonly canEdit: boolean;
	readonly canRetry: boolean;
	readonly checkingAccess: boolean;
	readonly accessError: string | undefined;
	checkAccess(): Promise<void>;
	readonly terms: Record<TermsGroup, TermsAutosave>;
	readonly state: SaveState;
	/** The failed save as a whole (no answer, no right), not a field's mistake. */
	readonly error: ApiError | null;
	/** Последний отказ, включая ошибки полей, пока не сохранён весь запрос. */
	readonly lastError: ApiError | null;
	/** The value a field shows: own unsaved one first, then the server's. */
	value<K extends SettingsField>(
		field: K,
		server: NonNullable<AppSettings[K]> | AppSettings[K]
	): SettingsPatch[K];
	/** Text: saved a moment after the last key. */
	edit<K extends SettingsField>(field: K, value: SettingsPatch[K]): void;
	/** Text that is saved only on Enter or when the field is left (`commitTyped`), not after a pause. */
	type<K extends TypedField>(field: K, value: SettingsPatch[K]): void;
	/** Enter or leaving the field: what was typed there goes into the queue. */
	commitTyped(field: TypedField): void;
	/** A choice or a switch: saved at once. */
	commit<K extends SettingsField>(field: K, value: SettingsPatch[K]): void;
	/** A whole number typed into a field; anything else is shown as a mistake and not sent. */
	editNumber(field: SettingsField, raw: string): void;
	/** The text of a number field: as typed while it is in use. */
	draft(field: SettingsField, server: number): string;
	/** The field is left: its draft goes, and the mistake that was only about the draft with it. */
	leave(field: SettingsField): void;
	/** A field or a path of the server inside it (`firm_links.2.url`). */
	fieldError(field: string): string | undefined;
	/** Some fields have a mistake (of the server or of what was typed), and it is not a failure of the whole save. */
	readonly fieldsFailed: boolean;
	pendingFields(): string[];
	discard(): void;
	/** При потере фокуса можно дождаться остальных записей без повтора отклонённых. */
	flush(options?: { retryFailed?: boolean }): Promise<boolean>;
	retry(): void;
	dispose(): void;
}

export function closeSettingsEditor(editor: SettingsEditor): void {
	void editor
		.flush()
		.then((ok) => {
			if (!ok) toast.show({ message: t.unsaved(errorReason(editor.lastError)), tone: 'danger' });
		})
		.finally(() => editor.dispose());
}

export function createSettingsEditor(opts: {
	can: () => boolean;
	refreshAccess: () => Promise<void>;
	/** Повтор договора, в том числе по blur, требует подтверждения совместимости сервера. */
	termsAvailable?: () => boolean;
	settings: () => AppSettings;
	save: (patch: SettingsPatch) => Promise<AppSettings>;
	/** Called after every answer: the catalogs of the program catch up. */
	refresh: () => Promise<void>;
	delayMs?: number;
}): SettingsEditor {
	// После отказа прежний список прав устарел. До успешного чтения /auth/me
	// запрещаем отправку из всех очередей этой формы, сохраняя ввод.
	let denied = $state.raw<ApiError | null>(null);
	let checkingAccess = $state(false);
	let accessError = $state<string>();
	let disposed = false;
	const can = () => !denied && opts.can();

	async function checkAccess() {
		if (checkingAccess || disposed) return;
		const refusal = denied;
		checkingAccess = true;
		accessError = undefined;
		try {
			await opts.refreshAccess();
			if (!disposed && refusal === denied) denied = null;
		} catch (error) {
			if (!disposed) accessError = errorReason(error);
		} finally {
			checkingAccess = false;
		}
	}

	// Пока шёл запрос, пользователь мог продолжить ввод. Его таймер не должен
	// повторить отказанную запись, даже если проверка уже вернула доступ.
	type Scope = TermsGroup | 'settings';
	let refused: Partial<Record<Scope, ApiError>> = {};
	async function save(scope: Scope, patch: SettingsPatch) {
		const prior = refused[scope];
		if (prior) throw prior;
		// В том числе отложенный ввод, таймер и повтор части PATCH после 422.
		if (!can()) {
			const error = denied ?? new ApiError(403, 'forbidden', t.readOnly, null);
			refused[scope] = error;
			throw error;
		}
		try {
			return await opts.save(patch);
		} catch (error) {
			if (error instanceof ApiError && error.status === 403 && !disposed) {
				refused[scope] = error;
				denied = error;
				void checkAccess();
			}
			throw error;
		}
	}

	const canEditTerms = () => can() && (opts.termsAvailable?.() ?? true);
	const createTerms = (group: TermsGroup) =>
		createTermsAutosave(group, {
			...opts,
			save: (patch) => save(group, patch),
			can: canEditTerms
		});
	const terms = { intake: createTerms('intake'), issue: createTerms('issue') };
	const contract = (field: string) => {
		if (field === 'intake_terms') return terms.intake;
		if (field === 'issue_terms') return terms.issue;
	};
	let errors = $state<Record<string, string>>({});
	let drafts = $state<Record<string, string>>({});
	/** Text typed but not yet handed to the queue. */
	let typed = $state<Record<string, SettingsPatch[SettingsField]>>({});
	/** Mistakes of what was typed that the server never saw. */
	let local = $state<Record<string, true>>({});

	const setError = (field: string, text: string | undefined) => {
		const next = { ...errors };
		if (text === undefined) delete next[field];
		else next[field] = text;
		errors = next;
	};
	const clearLocal = (field: string) => {
		if (!local[field]) return;
		const next = { ...local };
		delete next[field];
		local = next;
		setError(field, undefined);
	};

	async function send(patch: SettingsPatch) {
		await save('settings', patch);
		for (const f of Object.keys(patch)) setError(f, undefined);
		try {
			await opts.refresh();
		} catch {
			// The answer was saved; the lists catch up with the next read.
		}
	}

	let lastError = $state.raw<ApiError | null>(null);
	const inner = createAutosave<SettingsPatch>({
		delayMs: opts.delayMs ?? 600,
		keeps: (field, typed, server) =>
			field === 'firm_links' ? keptLinks(typed, server) : trimmedOnly(field, typed, server),
		save: async (patch) => {
			try {
				await saveWithoutRejected<SettingsPatch>(patch, {
					queue: inner,
					together: termsFields,
					send,
					dropRejected: false,
					rejected(e) {
						const fields = e.body?.fields ?? [];
						for (const f of fields) setError(f.field, fieldMessage(f.field, f.code, f.message));
						return fields.map((f) => fieldOfPath(f.field) as SettingsField);
					}
				});
				lastError = null;
			} catch (e) {
				lastError = e instanceof ApiError ? e : new ApiError(0, 'internal', ru.api.failed, null);
				throw e;
			}
		}
	});

	const unset = (field: SettingsField) => {
		clearLocal(field);
		// The mistakes of a list sit under the paths of its rows.
		const rest = Object.fromEntries(
			Object.entries(errors).filter(([path]) => fieldOfPath(path) !== field)
		);
		if (Object.keys(rest).length !== Object.keys(errors).length) errors = rest;
	};

	const queues = [inner, terms.intake, terms.issue];

	function saveField<K extends SettingsField>(
		field: K,
		value: SettingsPatch[K],
		immediate: boolean
	) {
		const group = contract(field);
		if (group) {
			if (typeof value === 'string') group.edit(value, immediate);
		} else if (immediate) inner.commit(field, value);
		else inner.edit(field, value);
	}

	/** Перед flush и повтором заменяем старые значения последним вводом в одном PATCH. */
	function enqueueTyped() {
		const all = Object.entries(typed) as [TypedField, SettingsPatch[TypedField]][];
		if (all.length === 0) return;
		typed = {};
		for (const [field, value] of all) inner.edit(field, value);
	}

	function pendingFields() {
		const fields = Object.keys({ ...inner.pending, ...typed });
		if (terms.intake.pending) fields.push('intake_terms');
		if (terms.issue.pending) fields.push('issue_terms');
		return fields;
	}
	const unsaved = () => pendingFields().length > 0;
	async function flush({ retryFailed = true } = {}): Promise<boolean> {
		const ready = queues.filter((queue) => {
			const error = queue.error;
			if (!error) return true;
			// Даже после возврата права пользователь сам выбирает «Повторить».
			if (error.status === 403) return false;
			if (retryFailed) return true;
			// Сохраняем новое значение, если сотрудник исправил указанное сервером поле.
			return (
				queue === inner &&
				error.code === 'validation' &&
				error.body?.fields.some(({ field }) => field in typed)
			);
		});
		// Постановка в отклонённую очередь запустила бы таймер повторной отправки.
		if (ready.includes(inner)) enqueueTyped();
		const results = await Promise.allSettled(ready.map((queue) => queue.flush()));
		return (
			ready.length === queues.length && results.every((r) => r.status === 'fulfilled') && !unsaved()
		);
	}

	function discard() {
		refused = {};
		typed = {};
		terms.intake.discard();
		terms.issue.discard();
		inner.discard(...(Object.keys(inner.pending) as SettingsField[]));
		if (inner.error) inner.retry();
		lastError = null;
	}
	const untrack = trackQueue({ unsaved, flush, discard });

	return {
		terms,
		discard,
		get canEdit() {
			return can();
		},
		get canRetry() {
			return inner.error ? can() : canEditTerms();
		},
		get checkingAccess() {
			return checkingAccess;
		},
		get accessError() {
			return accessError;
		},
		checkAccess,
		get state() {
			const states = queues.map((q) => q.state);
			if (states.includes('error')) return 'error';
			if (states.includes('saving')) return 'saving';
			return states.includes('saved') ? 'saved' : 'idle';
		},
		get lastError() {
			return lastError ?? terms.intake.error ?? terms.issue.error;
		},
		get error() {
			return (
				queues
					.map((q) => q.error)
					.find((e) => e && e.code !== 'validation' && e.code !== 'conflict') ?? null
			);
		},
		value: (field, server) =>
			(field in typed
				? typed[field]
				: (contract(field)?.text ??
					inner.value(
						field,
						server as SettingsPatch[typeof field]
					))) as SettingsPatch[typeof field],
		type(field, value) {
			if (!can()) return;
			unset(field);
			typed = { ...typed, [field]: value };
		},
		commitTyped(field) {
			if (!(field in typed) || !can()) return;
			const value = typed[field];
			const next = { ...typed };
			delete next[field];
			typed = next;
			saveField(field, value, true);
		},
		get fieldsFailed() {
			return (
				Object.keys(errors).length > 0 ||
				queues.some((q) => q.error?.code === 'validation' || q.error?.code === 'conflict')
			);
		},
		edit(field, value) {
			if (!can()) return;
			unset(field);
			saveField(field, value, false);
		},
		commit(field, value) {
			if (!can()) return;
			unset(field);
			if (field in typed) {
				const rest = { ...typed };
				delete rest[field];
				typed = rest;
			}
			saveField(field, value, true);
		},
		editNumber(field, raw) {
			if (!can()) return;
			drafts = { ...drafts, [field]: raw };
			unset(field);
			const text = raw.trim();
			if (INTEGER.test(text)) {
				inner.edit(field, Number(text) as never);
				return;
			}
			inner.discard(field);
			local = { ...local, [field]: true };
			setError(field, text === '' ? t.required : t.notNumber);
		},
		draft: (field, server) => drafts[field] ?? String(inner.value(field, server as never)),
		leave(field) {
			if (field in drafts) {
				const next = { ...drafts };
				delete next[field];
				drafts = next;
			}
			clearLocal(field);
		},
		fieldError: (field) =>
			errors[field] ?? contract(field)?.error?.body?.fields.find((f) => f.field === field)?.message,
		pendingFields,
		flush,
		retry: () => {
			if (!can()) return;
			if (inner.error) {
				enqueueTyped();
				delete refused.settings;
				inner.retry();
			}
			if (!canEditTerms()) return;
			for (const group of ['intake', 'issue'] as const) {
				if (!terms[group].error) continue;
				delete refused[group];
				terms[group].retry();
			}
		},
		dispose: () => {
			disposed = true;
			untrack();
			for (const queue of queues) queue.dispose();
		}
	};
}
