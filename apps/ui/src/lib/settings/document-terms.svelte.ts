import type { TermsGroup } from '$api/TermsGroup';
import type { TermsValue } from '$api/TermsValue';
import { updateSettings } from '#lib/api/catalogs.js';
import { app } from '#lib/app/context.svelte.js';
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

	async function commit(): Promise<boolean> {
		if (terms.conflict) return false;
		if (value.text === original.text && value.formatted === original.formatted) {
			if (!shared) terms.discard();
			return true;
		}
		const sent = { ...value };
		if (!terms.confirm(original, sent)) return false;
		try {
			await terms.flush();
		} catch {
			// Очередь хранит отказ и введённое для повтора.
			return false;
		}
		if (terms.pending) return false;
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
