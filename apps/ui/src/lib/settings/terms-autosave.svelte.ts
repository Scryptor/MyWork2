import type { AppSettings } from '$api/AppSettings';
import type { SettingsPatch } from '$api/SettingsPatch';
import type { TermsGroup } from '$api/TermsGroup';
import type { TermsValue } from '$api/TermsValue';
import { getSettings } from '#lib/api/catalogs.js';
import { ApiError } from '#lib/api/client.js';
import { createAutosave } from '#lib/orders/autosave.js';
import { termsPatch, termsValue } from './terms-patch.js';

interface Dispute {
	server: TermsValue;
	mine: TermsValue;
	error: ApiError;
}

export type TermsAutosave = ReturnType<typeof createTermsAutosave>;

/** Одна очередь на договор. Правки другого договора и реквизитов идут независимо. */
export function createTermsAutosave(
	group: TermsGroup,
	opts: {
		can: () => boolean;
		settings: () => AppSettings;
		save: (patch: SettingsPatch) => Promise<AppSettings>;
		refresh: () => Promise<void>;
		delayMs?: number;
	}
) {
	let expected: TermsValue;
	let dispute = $state.raw<Dispute | null>(null);
	// Если чтение справочников запаздывает, показываем уже подтверждённый ответ.
	let confirmed = $state.raw<{ source: AppSettings; value: TermsValue } | null>(null);
	const remember = (value: TermsValue) => {
		confirmed = { source: opts.settings(), value };
	};
	const queue = createAutosave<{ terms: TermsValue }>({
		delayMs: opts.delayMs ?? 600,
		async save({ terms }) {
			if (!terms) return;
			let saved;
			try {
				saved = await opts.save(termsPatch(group, expected, terms));
			} catch (error) {
				if (error instanceof ApiError && error.code === 'conflict' && queue.pending.terms) {
					// Параллельное обновление списка может отменить применение ответа в общих справочниках.
					const server = termsValue(group, await getSettings());
					// Пока шло чтение, могли дополнить текст или выйти без сохранения.
					const mine = queue.pending.terms;
					if (mine) {
						dispute = { mine, error, server };
						queue.discard('terms');
					}
				}
				throw error;
			}
			if (!queue.pending.terms) return;
			// Вторая правка, набранная до ответа, продолжает первую. Фоновое чтение
			// не должно подменить исходную версию этой правки.
			expected = termsValue(group, saved);
			remember(expected);
			try {
				await opts.refresh();
			} catch {
				// Запись прошла, справочники обновятся при следующем чтении.
			}
		}
	});

	function current(): TermsValue {
		if (dispute) return dispute.mine;
		const pending = queue.pending.terms;
		if (pending) return pending;
		const settings = opts.settings();
		return confirmed?.source === settings ? confirmed.value : termsValue(group, settings);
	}

	function change(next: TermsValue, immediate: boolean) {
		if (!opts.can()) return;
		if (dispute) {
			dispute = { ...dispute, mine: next };
			return;
		}
		if (!queue.pending.terms) expected = current();
		if (immediate) queue.commit('terms', next);
		else queue.edit('terms', next);
	}

	return {
		get text() {
			return current().text;
		},
		get formatted() {
			return current().formatted;
		},
		get conflict() {
			return dispute?.server ?? null;
		},
		get error() {
			return dispute?.error ?? queue.error;
		},
		get state() {
			return dispute ? ('error' as const) : queue.state;
		},
		get pending() {
			return !!(dispute || queue.pending.terms);
		},
		edit(text: string, immediate = false) {
			const value = current();
			// textarea видит CRLF и CR как LF. Тождественный ввод сохраняет исходные байты.
			const original = queue.pending.terms || dispute ? expected : value;
			if (text === original.text.replace(/\r\n?/g, '\n')) text = original.text;
			change({ text, formatted: value.formatted }, immediate);
		},
		setFormatted(formatted: boolean) {
			change({ text: current().text, formatted }, true);
		},
		acceptServer() {
			if (!dispute) return;
			remember(dispute.server);
			dispute = null;
			void opts.refresh().catch(() => {});
		},
		saveMine() {
			if (!dispute || !opts.can()) return;
			const { server, mine } = dispute;
			dispute = null;
			expected = server;
			queue.commit('terms', mine);
		},
		flush: () => queue.flush(),
		retry: () => {
			if (!dispute) queue.retry();
		},
		discard() {
			dispute = null;
			queue.discard('terms');
		},
		dispose: () => queue.dispose()
	};
}
