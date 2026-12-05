/** Знаки препинания в конце фразы остаются текстом, парные скобки в самом адресе сохраняются. */
function addressText(candidate: string): string {
	const brackets: string[] = [];
	let end = 0;
	for (const char of candidate) {
		if (char === '(' || char === '[') brackets.push(char);
		if (char === ')' && brackets.pop() !== '(') break;
		if (char === ']' && brackets.pop() !== '[') break;
		end += char.length;
	}
	return candidate.slice(0, end).replace(/[.,;:!?…]+$/u, '');
}

export function commentParts(body: string) {
	const parts: { text: string; link?: boolean }[] = [];
	const addresses = /\bhttps?:\/\/[^\s<>"'«»“”]+/giu;
	let offset = 0;
	for (const match of body.matchAll(addresses)) {
		const text = addressText(match[0]);
		if (!URL.canParse(text)) continue;
		if (match.index > offset) parts.push({ text: body.slice(offset, match.index) });
		parts.push({ text, link: true });
		offset = match.index + text.length;
	}
	if (offset < body.length) parts.push({ text: body.slice(offset) });
	return parts;
}
