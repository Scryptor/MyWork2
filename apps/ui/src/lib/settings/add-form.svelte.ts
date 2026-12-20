import { ru } from '#lib/i18n/ru.js';

/** После перехода к другому справочнику прежняя отправка не меняет новую форму. */
export function createAddForm(
	send: (value: string) => Promise<string | null>,
	onLateError?: (message: string) => void
) {
	let text = $state('');
	let error = $state<string>();
	let adding = $state(false);
	let revision = 0;

	return {
		get text() {
			return text;
		},
		set text(value: string) {
			text = value;
			error = undefined;
		},
		get error() {
			return error;
		},
		get adding() {
			return adding;
		},
		reset() {
			revision++;
			adding = false;
			text = '';
			error = undefined;
		},
		async submit() {
			if (adding) return;
			const value = text.trim();
			if (!value) {
				error = ru.settings.required;
				return;
			}
			const sent = revision;
			adding = true;
			error = undefined;
			try {
				const message = await send(value);
				if (sent !== revision) {
					if (message) onLateError?.(message);
					return;
				}
				if (message) error = message;
				else if (text.trim() === value) text = '';
			} finally {
				if (sent === revision) adding = false;
			}
		}
	};
}
