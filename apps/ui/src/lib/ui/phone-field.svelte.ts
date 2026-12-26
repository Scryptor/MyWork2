import { tick } from 'svelte';
import type { ClientPhone } from '$api/ClientPhone';
import {
	analysePhone,
	clientPhone,
	entryFor,
	multipleNumbers,
	nationalText,
	phoneDraft,
	type PhoneDraft,
	type PhoneEntry
} from '#lib/format/phone-entry.js';
import { dialNumber, formatPhone, phoneDigits } from '#lib/format/phone.js';
import { ru } from '#lib/i18n/ru.js';

interface FieldOptions {
	readonly row: PhoneDraft;
	readonly defaultCountry?: string;
	readonly disabled?: boolean;
	/** При приёме сохраняем даже недописанный ввод в черновике. */
	readonly onphone?: (next: PhoneDraft) => void;
	/** В карточке клиента передаём только готовый номер после выхода. */
	readonly oncommit?: (next: ClientPhone) => void;
	onchange?: () => void;
}

/** Общий ввод для поля с подсказками и простого телефона. */
export function phoneField(options: FieldOptions) {
	let pending = $state.raw<PhoneDraft>();
	let editing = $state(false);
	let check = $state(false);
	let rejected = $derived(!!options.row.rejectedPaste);
	let menu = $state(false);
	let replacing = false;
	const row = $derived(pending ?? options.row);
	const entry = $derived(entryFor(row, options.defaultCountry ?? 'none'));
	const result = $derived(analysePhone(entry));
	const domestic = $derived(entry.selected === 'RU' || entry.selected === 'KZ');
	const explicit = $derived(entry.text.trimStart().startsWith('+'));
	const prefix = $derived(explicit && result.code ? '+' + result.code : '');
	const shown = $derived(
		!row.entry && !row.country && !result.code
			? formatPhone(row.phone)
			: nationalText(entry, result, !editing)
	);
	const local = $derived(!editing && !!result.phone && !result.error && result.country === 'none');
	const error = $derived.by(() => {
		const t = ru.phoneCountry.errors;
		if (rejected) return t.multiple;
		if (!check || !row.entry) return;
		if (result.error) return t[result.error];
	});

	function change(next: PhoneEntry, format = false) {
		const draft = phoneDraft(next, options.row.note);
		rejected = false;
		check = format;
		editing = !format;
		if (options.onphone) options.onphone(draft);
		else pending = draft;
		options.onchange?.();
	}

	function type(text: string, format = false, replace = false) {
		const full = text.trimStart().startsWith('+');
		let raw = replace || !text || full ? text : prefix + text;
		// В полном номере через 8/7 поле скрывает первую цифру. При дописывании
		// одиннадцатой видимой цифры возвращаем её для проверки и исправления.
		const previous = domestic && !explicit && !result.error ? phoneDigits(entry.text) : '';
		const restore =
			!replace &&
			!full &&
			/^[78]\d{10}$/.test(previous) &&
			phoneDigits(shown) === previous.slice(1) &&
			phoneDigits(raw).length > 10;
		if (restore) raw = previous[0] + raw;
		// Метка ранее сохранённой строки относится к прежнему номеру. Ручной выбор
		// в текущем вводе, напротив, сохраняется даже для общего кода.
		const replaceSaved = !row.entry && !!row.phone && (replace || full);
		change(
			replaceSaved ? { selected: entry.selected, text: raw } : { ...entry, text: raw },
			format
		);
		return restore;
	}

	function allSelected(input: HTMLInputElement) {
		return (
			input.value.length > 0 &&
			input.selectionStart === 0 &&
			input.selectionEnd === input.value.length
		);
	}

	function finish() {
		editing = false;
		check = true;
		// Удаление выполняется отдельной командой. Пустая правка отменяется.
		if (pending?.entry && !pending.entry.text.trim() && options.row.phone) pending = undefined;
		if (!pending || error || !result.phone || options.disabled || !options.oncommit) return;
		const saved = clientPhone({ ...pending, note: options.row.note });
		pending = undefined;
		if (saved.phone !== options.row.phone || saved.country !== options.row.country)
			options.oncommit(saved);
	}

	return {
		get readyToCommit() {
			return !!pending && !!result.phone && !result.error && !rejected && !options.disabled;
		},
		get hasInvalidEdit() {
			return !options.disabled && (rejected || (!!pending && !!result.error));
		},
		get shown() {
			return shown;
		},
		get code() {
			return local ? '' : result.code;
		},
		get country() {
			return result.country === 'none' && result.code && !local ? entry.selected : result.country;
		},
		get error() {
			return error;
		},
		get query() {
			return rejected || menu ? '' : result.query;
		},
		get queryCountry() {
			return result.queryCountry;
		},
		beforeinput(event: InputEvent & { currentTarget: HTMLInputElement }) {
			replacing = allSelected(event.currentTarget);
		},
		input(event: Event & { currentTarget: HTMLInputElement }) {
			const input = event.currentTarget;
			const caret = input.selectionStart;
			const restored = type(input.value, false, replacing);
			if (restored && caret !== null && caret < input.value.length) {
				void tick().then(() => input.setSelectionRange(caret + 1, caret + 1));
			}
			replacing = false;
		},
		paste(event: ClipboardEvent & { currentTarget: HTMLInputElement }) {
			const text = event.clipboardData?.getData('text/plain')?.trim();
			if (!text || options.disabled) return;
			if (multipleNumbers(text, entry.selected)) {
				event.preventDefault();
				rejected = true;
				options.onphone?.({ ...options.row, rejectedPaste: true });
				return;
			}
			const input = event.currentTarget;
			const all = allSelected(input);
			const domesticNumber = domestic && /^[78]\d{10}$/.test(phoneDigits(text));
			if (text.startsWith('+') || all || domesticNumber || !input.value) {
				event.preventDefault();
				type(text, true, all || domesticNumber);
			}
		},
		copy(event: ClipboardEvent & { currentTarget: HTMLInputElement }) {
			const input = event.currentTarget;
			if (!event.clipboardData || !allSelected(input)) return;
			const full = result.error ? prefix + input.value : dialNumber(row.phone, row.country);
			event.clipboardData.setData('text/plain', full);
			event.preventDefault();
		},
		keydown(event: KeyboardEvent) {
			if (event.key === 'Backspace' && (prefix || rejected) && !shown) {
				event.preventDefault();
				type('');
			}
		},
		select(selected: string) {
			const text =
				result.error === 'multiple'
					? entry.text
					: result.error
						? phoneDigits(nationalText(entry, result, false))
						: result.national;
			change({ text, selected, manual: true }, true);
		},
		open() {
			menu = true;
		},
		close(resume: boolean) {
			menu = false;
			if (!resume) finish();
		},
		blur(event: FocusEvent) {
			if (menu) return;
			const box = event.currentTarget instanceof Element && event.currentTarget.closest('.mw-box');
			if (
				box &&
				event.relatedTarget instanceof Node &&
				box.contains(event.relatedTarget) &&
				event.relatedTarget instanceof Element &&
				event.relatedTarget.matches('input,[data-phone-country]')
			)
				return;
			finish();
		},
		finish
	};
}
