// @vitest-environment node
import { expect, it } from 'vitest';
import base from './base.css?raw';
import { readSources } from './source-scan.test-helper.js';

const components = await readSources(
	import.meta.glob<string>('/src/**/*.svelte', {
		query: '?raw',
		import: 'default'
	})
);

/** The numbers of `size={…}` on a component tag: `size={16}`, `size={small ? 14 : 16}`. */
function iconSizes(source: string): number[] {
	const out: number[] = [];
	for (const tag of source.matchAll(/<[A-Z][\w.]*\b[^<>]*?\ssize=\{([^}]*)\}/g))
		for (const n of tag[1]!.matchAll(/(?<![\w.'"-])\d+(?:\.\d+)?(?![\w.'"-])/g))
			out.push(Number(n[0]));
	return out;
}

/** The sizes `base.css` maps to rem, on both attributes. */
function mapped(css: string, attr: 'width' | 'height'): Set<number> {
	const values = new Set<number>();
	const rule = new RegExp(
		'\\.lucide\\[' +
			attr +
			"='(\\d+)'\\]\\s*\\{\\s*" +
			attr +
			':\\s*(\\d+(?:\\.\\d+)?)rem;?\\s*\\}',
		'g'
	);
	for (const match of css.matchAll(rule)) {
		const pixels = Number(match[1]);
		if (Number(match[2]) === pixels / 16) values.add(pixels);
	}
	return values;
}

// Lucide writes `size` as width and height in px, which would not grow with the UI scale: base.css maps
// every size in use to rem. A new size needs its two rules there.
it('every icon size in use has its rem rules in base.css', () => {
	// The icons in use are found (dozens of them), so an empty list below means something.
	expect(Object.values(components).flatMap(iconSizes).length).toBeGreaterThan(40);
	const widths = mapped(base, 'width');
	const heights = mapped(base, 'height');
	const missing = Object.entries(components).flatMap(([path, src]) =>
		iconSizes(src)
			.filter((n) => !widths.has(n) || !heights.has(n))
			.map((n) => `${path}: size={${n}}`)
	);
	expect(missing).toEqual([]);
});

it('the size check reads what it should', () => {
	expect(iconSizes('<Phone size={16} aria-hidden="true" />')).toEqual([16]);
	expect(iconSizes(`<Icon size={size === 'sm' ? 14 : 16} />`)).toEqual([14, 16]);
	expect(iconSizes('<Phone\n\tsize={22}\n/>')).toEqual([22]);
	expect(iconSizes('<p style:font-size={`var(--text-${size})`}>')).toEqual([]);
	expect(iconSizes('<Button size="sm">')).toEqual([]);
	expect(mapped(".lucide[height='14'] { height: 0.875rem; }", 'height')).toEqual(new Set([14]));
	for (const declaration of ['', 'width: 0.875rem;', 'height: 14px;', 'height: 2rem;']) {
		expect(mapped(".lucide[height='14'] { " + declaration + ' }', 'height').size).toBe(0);
	}
});
