import { expect, it } from 'vitest';
import { rawColors, readSources } from './source-scan.test-helper.js';

const files = await readSources(
	import.meta.glob<string>('/src/**/*.{svelte,css,ts}', {
		query: '?raw',
		import: 'default'
	})
);

it('has no raw colors outside tokens.css', () => {
	const checked = Object.entries(files).filter(
		([p]) => p !== '/src/lib/design/tokens.css' && !/\.test(-helper)?\.ts$/.test(p)
	);
	expect(checked.length).toBeGreaterThan(0);
	const bad = checked.flatMap(([p, src]) => rawColors(p, src).map((token) => p + ': ' + token));
	expect(bad).toEqual([]);
});

it.each<[string, string]>([
	['palette.ts', "const a = '#e11d48';"],
	['palette.ts', "const type = 'image/*'; const color = '#123'; /* конец */"],
	['page.svelte', '<style>p { color: white; }</style>'],
	['page.svelte', '<div style="background: black"></div>'],
	['page.svelte', '<div style:color="blue"></div>'],
	['page.css', '.x { border: 1px solid rebeccapurple; }'],
	...[
		'rgb(23 10 5)',
		'rgba(23, 10, 5, 0.1)',
		'hsl(22 20% 30%)',
		'hsla(22, 20%, 30%, 0.1)',
		'oklch(90% 0.1 40)',
		'oklab(50% 0.02 0.02)',
		'lab(60% 0 0)',
		'lch(65% 45 100)',
		'hwb(60 5% 10%)',
		'color(display-p3 1 0 0)'
	].map((value): [string, string] => ['palette.ts', `const c = '${value}';`])
])('находит цвет в %s, %s', (path, src) => {
	expect(rawColors(path, src).length).toBeGreaterThan(0);
});

it('допускает названия статусов, переменные и смесь токенов', () => {
	expect(rawColors('view.ts', "const s = { color: 'green', label: 'color: red' };")).toEqual([]);
	expect(
		rawColors(
			'page.svelte',
			[
				"<script>const s = {color: 'green'}</script>",
				'<!-- <p style="color: red"> -->',
				'<style>.x { /* color: #333; */ color: var(--st-red-bg);',
				'background: color-mix(in srgb, var(--red) 15%, transparent); }</style>'
			].join('\n')
		)
	).toEqual([]);
});
