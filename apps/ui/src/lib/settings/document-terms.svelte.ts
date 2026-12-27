import type { TermsGroup } from '$api/TermsGroup';
import type { TermsValue } from '$api/TermsValue';
import { updateSettings } from '#lib/api/catalogs.js';
import { app } from '#lib/app/context.svelte.js';
import { uncertainWrite } from '#lib/orders/write-context.js';
import { createTermsAutosave, type TermsAutosave } from './terms-autosave.svelte.js';

/** До подтверждения ни лист, ни просмотр типового текста не меняют очередь настроек. */
export function createDocumentTerms(
	group: TermsGroup,
	initial: TermsValue,
	shared?: TermsAutosave
) {
	const terms =
		shared ??
		createTermsAutosave(group, {
			can: () => app.can('settings_manage'),
			settings: () => app.settings,
			save: updateSettings,
			refresh: () => app.refreshCatalogs()
		});
	let original = { ...initial };
	let value = $state.raw(original);
	let writing: Promise<boolean> | null = null;
	let uncertain = false;

	async function commit(): Promise<boolean> {
		if (terms.conflict) return false;
		// Потерянный ответ мог относиться к успешной записи. Пока не сверили
		// результат с сервером, даже исходную пару проверяем с прежним условием.
		if (!uncertain && value.text === original.text && value.formatted === original.formatted) {
			if (!shared) terms.discard();
			return true;
		}
		const sent = { ...value };
		if (!terms.confirm(original, sent)) return false;
		try {
			await terms.flush();
		} catch (error) {
			uncertain ||= uncertainWrite(error);
			return false;
		}
		if (terms.pending) return false;
		uncertain = false;
		original = sent;
		return true;
	}

	return {
		get value() {
			return { ...value };
		},
		get conflict() {
			return terms.conflict && { ...terms.conflict };
		},
		get error() {
			return terms.error;
		},
		preview(next: TermsValue) {
			if (!writing) value = { ...next };
		},
		save(): Promise<boolean> {
			return (writing ??= commit().finally(() => {
				writing = null;
			}));
		},
		cancel() {
			if (writing) return;
			if (!shared) terms.discard();
			value = original;
		},
		dispose() {
			if (shared) return;
			terms.discard();
			terms.dispose();
		}
	};
}
