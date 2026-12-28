import { readFileSync } from 'node:fs';
import { join } from 'node:path';

/** В разовом прогоне читаем исходники напрямую, без сборки тысячи модулей ?raw.
 * В режиме наблюдения Vitest нужны импорты, чтобы перезапускать проверки при правках. */
export async function readSources(
	files: Record<string, () => Promise<string>>
): Promise<Record<string, string>> {
	if (process.env.VITEST_MODE === 'WATCH') {
		return Object.fromEntries(
			await Promise.all(
				Object.entries(files).map(async ([path, load]) => [path, await load()] as const)
			)
		);
	}
	const root = join(import.meta.dirname, '../../..');
	return Object.fromEntries(
		Object.keys(files).map((path) => [path, readFileSync(join(root, path), 'utf8')])
	);
}

/** Сначала пропускаем строки целиком, в том числе MIME-типы и адреса. */
export function stripComments(src: string): string {
	return src.replace(
		/"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|\x60(?:\\[\s\S]|[^\x60\\])*\x60|(\/\*[\s\S]*?\*\/|<!--[\s\S]*?-->|(?<!:)\/\/[^\r\n]*)/g,
		(text, comment) => (comment ? ' ' : text)
	);
}

function styles(path: string, src: string): string[] {
	if (path.endsWith('.css')) return [src];
	if (!path.endsWith('.svelte')) return [];
	const markup = src.replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, '');
	const blocks = Array.from(markup.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi), (m) => m[1]!);
	for (const attr of markup.matchAll(/\bstyle(?::([\w-]+))?\s*=\s*(["'])(.*?)\2/gs)) {
		blocks.push(attr[1] ? attr[1] + ':' + attr[3] : attr[3]!);
	}
	return blocks;
}

const colorValue =
	/#(?:[a-f\d]{3,4}|[a-f\d]{6}|[a-f\d]{8})\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch|hwb)\(|\bcolor\(\s*(?:--[\w-]+|(?:a98|prophoto|rec2020|display-p3|srgb|xyz)[\w-]*)\s/gi;
const colorProperty =
	/(?:^|[;{])\s*(?:color|background(?:-color)?|(?:border|outline)(?:-[\w-]+)?|(?:box|text)-shadow|fill|stroke|[\w-]+-color)\s*:\s*([^;}]+)/gi;

export function rawColors(path: string, src: string): string[] {
	const clean = stripComments(src);
	const found = Array.from(clean.matchAll(colorValue), (m) => m[0]);
	// В скриптах 'green' и 'red' также обозначают статусы. Проверяем имена только в CSS.
	for (const css of styles(path, clean)) {
		for (const match of css.matchAll(colorProperty)) {
			const value = match[1]!.replace(/\b(?:var|url)\([^)]*\)/gi, '');
			for (const word of value.match(/[a-z][\w-]*/gi) ?? []) {
				if (/^(?:inherit|initial|revert|revert-layer|unset|transparent|currentcolor)$/i.test(word))
					continue;
				if (CSS.supports('color', word)) found.push(word);
			}
		}
	}
	return found;
}

export function windowWidthReads(path: string, src: string): string[] {
	const clean = stripComments(src);
	const found: string[] = [];
	if (path !== '/src/lib/design/prefs.svelte.ts' && /\binnerWidth\b/.test(clean))
		found.push('innerWidth');
	const imported =
		/\bimport\s+(?:type\s+)?\{[^}]*\bMediaQuery\b[^}]*\}\s*from\s*['"]svelte\/reactivity['"]/;
	if (imported.test(clean) || /\bnew\s+(?:\w+\.)?MediaQuery\s*\(/.test(clean))
		found.push('MediaQuery');
	return found;
}
