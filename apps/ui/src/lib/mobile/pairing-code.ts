/** Тире на экране служит разделителем. В обмене участвуют только цифры. */
export function formatPairingCode(value: string) {
	return value.length <= 3 ? value : value.slice(0, 3) + '–' + value.slice(3);
}

export function withoutSeparators(value: string) {
	return value.replace(/[\s\p{Dash_Punctuation}−]/gu, '');
}
