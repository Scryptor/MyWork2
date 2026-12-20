/** PNG каждой страницы живёт до закрытия или замены предпросмотра. */
export function pageUrls(pages: readonly string[]): string[] {
	const urls: string[] = [];
	try {
		for (const page of pages) {
			const bytes = Uint8Array.from(atob(page), (c) => c.charCodeAt(0));
			urls.push(URL.createObjectURL(new Blob([bytes], { type: 'image/png' })));
		}
		return urls;
	} catch (error) {
		freeUrls(urls);
		throw error;
	}
}

export function freeUrls(urls: readonly string[]): void {
	for (const url of urls) URL.revokeObjectURL(url);
}

/**
 * The checked pages (`checked[i]` — page i + 1) as `pages` of the server: numbers and ranges by commas.
 * Null when every page is checked: the whole document, no parameter. Empty when none is: nothing to print.
 */
export function pageSelection(checked: boolean[]): string | null {
	if (checked.every(Boolean)) return null;
	const parts: string[] = [];
	let start = 0;
	while (start < checked.length) {
		if (!checked[start]) {
			start++;
			continue;
		}
		let end = start;
		while (checked[end + 1]) end++;
		parts.push(end === start ? `${start + 1}` : `${start + 1}-${end + 1}`);
		start = end + 1;
	}
	return parts.join(',');
}
