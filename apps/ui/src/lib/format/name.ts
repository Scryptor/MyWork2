const ORG_FORMS = new Set([
	'ООО',
	'ОАО',
	'ЗАО',
	'ПАО',
	'АО',
	'ИП',
	'ЧП',
	'ТОО',
	'МУП',
	'ГУП',
	'ФГУП',
	'НКО',
	'ТЦ',
	'СЦ'
]);

function words(s: string): string[] {
	return s.split(/\s+/).filter((w) => w !== '');
}

function capitalize(word: string): string {
	return word
		.split('-')
		.map((p) => (p === '' ? p : p.charAt(0).toUpperCase() + p.slice(1).toLowerCase()))
		.join('-');
}

/** При приёме исправляем только похожие на ФИО слова и инициалы. Разделители сохраняем. */
export function correctPersonalName(typed: string): string {
	const parts = words(typed);
	if (parts.length > 3) return typed;
	for (const part of parts) {
		if (ORG_FORMS.has(part.toUpperCase())) return typed;
		if (
			!/^\p{Script=Cyrillic}+(?:[-‐‑]\p{Script=Cyrillic}+)*$/u.test(part) &&
			!/^(?:\p{Script=Cyrillic}\.){1,2}$/u.test(part)
		)
			return typed;
	}
	return typed.replace(/\p{Script=Cyrillic}+/gu, capitalize);
}

/** Old databases store names in capitals: show them in normal case. */
export function displayName(stored: string): string {
	const ws = words(stored);
	if (ws.length === 0) return '';
	const hasLower = ws.some((w) => w !== w.toUpperCase());
	if (hasLower) return ws.join(' ');
	return ws
		.map((w) => (ORG_FORMS.has(w) ? w : w.replace(/\p{L}[\p{L}\p{M}\p{N}'’]*/gu, capitalize)))
		.join(' ');
}

export function shortName(stored: string): string {
	const ws = words(displayName(stored));
	const first = ws[0];
	if (first === undefined) return '';
	if (ORG_FORMS.has(first) || ws.length === 1) return ws.join(' ');
	const letters = ws.slice(1).flatMap((w) => {
		if (/^(?:\p{L}\.){2,}$/u.test(w)) return w.split('.').slice(0, -1);
		const letter = w.match(/[\p{L}\p{N}]/u)?.[0];
		return letter ? [letter] : [];
	});
	return [first, ...letters.map((letter) => letter.toUpperCase() + '.')].join(' ');
}

export function initials(stored: string): string {
	const ws = words(stored);
	const letters = ws.slice(0, 2).map((w) => w.charAt(0).toUpperCase());
	return letters.length === 0 ? '?' : letters.join('');
}
