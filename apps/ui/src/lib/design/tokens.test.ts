// @vitest-environment node
import { describe, expect, it } from 'vitest';
import css from './tokens.css?raw';
import report from '../reports/OrdersReport.svelte?raw';
import { contrastRatio } from './contrast.js';
import { readSources } from './source-scan.test-helper.js';
import { STATUS_HUES } from './status-colors.js';
import { ROW_REM } from '../ui/table/sizes.js';

function blockBody(source: string, selector: string): string {
	const start = source.indexOf(selector + ' {');
	if (start < 0) throw new Error(`no block ${selector}`);
	const open = source.indexOf('{', start);
	const close = source.indexOf('\n}', open);
	return source.slice(open + 1, close);
}

function parseVars(body: string): Map<string, string> {
	const map = new Map<string, string>();
	for (const m of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
		map.set(m[1]!, m[2]!.trim());
	}
	return map;
}

const light = parseVars(blockBody(css, ":root,\n[data-theme='light']"));
const dark = parseVars(blockBody(css, "[data-theme='dark']"));

function get(map: Map<string, string>, name: string): string {
	const v = map.get(name);
	if (v === undefined) throw new Error(`missing ${name}`);
	return v;
}

const themes = [
	['light', light],
	['dark', dark]
] as const;

describe('tokens: contrast pairs of spec 3.1', () => {
	for (const [name, map] of themes) {
		it(`text on backgrounds >= 4.5 (${name})`, () => {
			for (const fg of ['--text', '--text-2', '--text-3']) {
				for (const bg of ['--bg', '--surface', '--surface-2']) {
					expect(
						contrastRatio(get(map, fg), get(map, bg)),
						`${fg} on ${bg}`
					).toBeGreaterThanOrEqual(4.5);
				}
			}
		});
		it(`report figures on the summary, table and total >= 4.5 (${name})`, () => {
			for (const metric of ['revenue', 'costs', 'profit']) {
				const rule = new RegExp(`\\.${metric}\\s*\\{[^}]*?color:\\s*var\\((--[\\w-]+)\\)`);
				const token = report.match(rule)?.[1];
				if (!token) throw new Error(`Missing report text color for ${metric}`);
				for (const background of ['--bg', '--surface', '--surface-3']) {
					expect(
						contrastRatio(get(map, token), get(map, background)),
						`${metric} on ${background}`
					).toBeGreaterThanOrEqual(4.5);
				}
			}
		});
		it(`accent, danger and soft pairs >= 4.5 (${name})`, () => {
			const pairs: [string, string][] = [
				['--on-accent', '--accent'],
				['--on-danger', '--danger'],
				['--accent-text', '--accent-soft'],
				['--danger-text', '--danger-soft'],
				['--warning-text', '--warning-soft'],
				['--success-text', '--success-soft'],
				['--info-text', '--info-soft'],
				['--accent', '--surface']
			];
			for (const [fg, bg] of pairs) {
				expect(contrastRatio(get(map, fg), get(map, bg)), `${fg} on ${bg}`).toBeGreaterThanOrEqual(
					4.5
				);
			}
		});
		it(`border-strong on surface >= 1.5 (${name})`, () => {
			expect(
				contrastRatio(get(map, '--border-strong'), get(map, '--surface'))
			).toBeGreaterThanOrEqual(1.5);
		});
		it(`рамка обязательного поля заметнее обычной и спокойнее ошибки и фокуса (${name})`, () => {
			const weight = get(map, '--required-mix');
			expect(weight).toBe(name === 'dark' ? '32%' : '50%');
			const share = parseFloat(weight) / 100;
			const channels = (key: string) =>
				get(map, key)
					.slice(1)
					.match(/../g)!
					.map((pair) => parseInt(pair, 16));
			const border = channels('--border-strong');
			const ratio = (value: string) => contrastRatio(value, get(map, '--surface'));
			for (const hue of ['amber', 'blue', 'violet']) {
				const mixed = channels(`--st-${hue}-fg`).map((v, i) =>
					Math.round(share * v + (1 - share) * border[i]!)
				);
				const contrast = ratio(`rgb(${mixed.join(', ')})`);
				expect(contrast).toBeGreaterThan(ratio(get(map, '--border-strong')));
				expect(contrast).toBeLessThan(ratio(get(map, '--danger')));
				expect(contrast).toBeLessThan(ratio(get(map, '--focus')));
			}
		});
		it(`every status hue has bg/fg/dot, fg on bg >= 4.5 (${name})`, () => {
			for (const h of STATUS_HUES) {
				const bg = get(map, `--st-${h}-bg`);
				const fg = get(map, `--st-${h}-fg`);
				get(map, `--st-${h}-dot`);
				expect(contrastRatio(fg, bg), h).toBeGreaterThanOrEqual(4.5);
			}
		});
		it(`text on a status filled with its dot >= 4.5 (${name})`, () => {
			const fg = get(map, '--st-on-dot');
			for (const h of STATUS_HUES) {
				expect(contrastRatio(fg, get(map, `--st-${h}-dot`)), h).toBeGreaterThanOrEqual(4.5);
			}
		});
	}
});

describe('tokens: values match the spec', () => {
	it('подмешивает оттенок рамки только при поддержке color-mix', () => {
		const fallback = parseVars(blockBody(css, ':root'));
		expect(get(fallback, '--required-border')).toBe('var(--border-strong)');
		const supported = parseVars(
			blockBody(css, '@supports (color: color-mix(in srgb, currentColor, transparent))')
		);
		const mix = get(supported, '--required-border');
		expect(mix).toMatch(/^color-mix\(\s*in srgb,/);
		expect(mix).toContain('var(--required-hue) var(--required-mix)');
		expect(mix).toContain('var(--border-strong)');
	});
	it('has spec values', () => {
		expect(get(light, '--accent')).toBe('#0b7a6d');
		expect(get(dark, '--accent')).toBe('#2bb3a0');
		expect(get(light, '--bg')).toBe('#f4f3f1');
		expect(get(light, '--focus')).toBe('#0e8a7b');
		expect(get(light, '--st-amber-fg')).toBe('#7f5300');
		expect(get(dark, '--st-pink-bg')).toBe('#3a1a2b');
		expect(get(light, '--scrim')).toBe('rgb(34 32 28 / 0.28)');
		expect(get(light, '--space-4')).toBe('1rem');
		expect(get(light, '--z-tooltip')).toBe('80');
	});
	it('white on #0e8a7b justifies #0b7a6d', () => {
		const r = contrastRatio('#ffffff', '#0e8a7b');
		expect(r).toBeGreaterThan(4.24);
		expect(r).toBeLessThan(4.26);
	});
	it('reduced motion zeroes durations', () => {
		expect(css).toMatch(/prefers-reduced-motion: reduce[\s\S]*--duration-fast: 0\.01ms/);
	});
});

describe('tokens: denser defaults (spec 3.3, 3.4, decision 48)', () => {
	it('has the new sizes', () => {
		const want: Record<string, string> = {
			'--text-xs': '0.6875rem',
			'--text-sm': '0.75rem',
			'--text-md': '0.8125rem',
			'--text-lg': '0.9375rem',
			'--text-xl': '1.125rem',
			'--text-2xl': '1.375rem',
			'--control-sm': '1.5rem',
			'--control-md': '1.875rem',
			'--control-lg': '2.25rem',
			'--row-height': '2rem',
			'--topbar-height': '2.75rem',
			'--sidebar-width': '13rem',
			'--rail-width': '3rem',
			'--topbar-named-max': '14rem',
			'--topbar-search-max': '24rem',
			'--panel-width': '28rem',
			'--sheet-width': '64rem'
		};
		for (const [name, value] of Object.entries(want)) expect(get(light, name), name).toBe(value);
	});
	it('keeps the coarse-pointer controls at least 44px, also at 90 %', () => {
		const coarse = parseVars(blockBody(css, '@media (pointer: coarse)'));
		for (const name of ['--control-sm', '--control-md', '--control-lg'])
			expect(get(coarse, name), name).toBe('var(--touch-target)');
		expect(get(light, '--touch-target')).toBe('max(2.75rem, 44px)');
		// The narrow menu stays wider than its touch-sized icons.
		expect(get(coarse, '--rail-width')).toBe('max(3rem, calc(var(--control-lg) + var(--space-1)))');
	});
	it('ROW_REM matches --row-height of both densities', () => {
		const compact = parseVars(blockBody(css, ":root[data-density='compact']"));
		expect(`${ROW_REM.comfortable}rem`).toBe(get(light, '--row-height'));
		expect(`${ROW_REM.compact}rem`).toBe(get(compact, '--row-height'));
	});
});

const files = await readSources(
	import.meta.glob<string>('/src/**/*.{svelte,css}', {
		query: '?raw',
		import: 'default'
	})
);

describe('tokens: sizes live only here', () => {
	const strip = (s: string) => s.replace(/\/\*[\s\S]*?\*\//g, '').replace(/<!--[\s\S]*?-->/g, '');
	const outside = Object.entries(files).filter(([p]) => p !== '/src/lib/design/tokens.css');

	it('has no 2.75rem literal outside tokens.css: touch sizes come from --control-*', () => {
		expect(outside.length).toBeGreaterThan(0);
		const bad = outside.filter(([, src]) => /2\.75rem/.test(strip(src))).map(([p]) => p);
		expect(bad).toEqual([]);
	});
	it('has no literal widths of the top bar name, side panel and sheet in components', () => {
		const bad = outside
			.filter(([p]) => /\/(AppTopBar|SlideOver|Sheet)\.svelte$/.test(p))
			.filter(([, src]) => /\b(?:14|28|64)rem\b/.test(strip(src)))
			.map(([p]) => p);
		expect(bad).toEqual([]);
	});
	it('limits direct touch sizes to status choices, bottom navigation, issue and stock controls', () => {
		const narrowIssueControls = {
			IssueDialog: '.buttons :global(button)',
			IssuePayment: '.methods :global(label)',
			IssueWorkPicker: '.choices button'
		};
		const stockControls = {
			'/src/lib/stock/StockAddDialog.svelte': ['.actions.phone'],
			'/src/lib/stock/catalog/StockNameLookup.svelte': ['.mw-option'],
			'/src/lib/stock/catalog/catalog.css': ['.stock-offer-pick.btn', '.stock-offer-actions .ib'],
			'/src/lib/stock/load/LoadEdit.svelte': ['.buttons :global(.btn)'],
			'/src/lib/stock/catalog/CatalogSearch.svelte': ['.search :global(:is(.btn, .mw-box))'],
			'/src/lib/stock/load/LoadRow.svelte': ['.caption', '.mobile .open'],
			'/src/lib/stock/load/LoadSource.svelte': ['.modes :global(.seg label)'],
			'/src/lib/stock/load/StockLoadSheet.svelte': ['.mw-sheet:has(.stock-load)'],
			'/src/routes/(app)/stock/+page.svelte': ['.phone-actions']
		};
		const users = outside.filter(([, src]) => /--touch-target/.test(strip(src))).map(([p]) => p);
		expect(users.sort()).toEqual(
			[
				...Object.keys(narrowIssueControls).map((name) => `/src/lib/orders/${name}.svelte`),
				'/src/lib/ui/StatusPicker.svelte',
				'/src/lib/ui/shell/BottomNav.svelte',
				...Object.keys(stockControls)
			].sort()
		);
		for (const [path, selectors] of Object.entries(stockControls)) {
			const rules = strip(files[path]!)
				.split('}')
				.filter((rule) => rule.includes('--touch-target'));
			expect(rules, path).toHaveLength(selectors.length);
			for (const [i, rule] of rules.entries()) {
				const [selector, body] = rule.split('{');
				expect(selector, path).toContain(selectors[i]);
				expect(body, path).toMatch(/min-(?:height|width): var\(--touch-target\)/);
			}
		}
		for (const [name, selector] of Object.entries(narrowIssueControls)) {
			const source = strip(files[`/src/lib/orders/${name}.svelte`]!);
			expect(source.match(/--touch-target/g), name).toHaveLength(1);
			const rule = source.split(`:global([data-width='xs']) ${selector} {`)[1]?.split('}')[0];
			expect(rule, name).toContain('min-height: var(--touch-target)');
		}
		const picker = strip(files['/src/lib/ui/StatusPicker.svelte']!);
		const rule = (sel: string) => new RegExp(`\\n\\t${sel} \\{[^}]*\\}`).exec(picker)?.[0] ?? '';
		expect(rule('\\.choice')).toContain('min-height: var(--touch-target)');
		expect(rule('\\.trigger')).toContain('min-height: var(--control-md)');
		const nav = strip(files['/src/lib/ui/shell/BottomNav.svelte']!);
		expect(/\n\t\.item \{[^}]*min-height: var\(--touch-target\)/.test(nav)).toBe(true);
	});
	it('styles no global .btn.named', () => {
		const bad = outside.filter(([, src]) => /\.btn\.named/.test(strip(src))).map(([p]) => p);
		expect(bad).toEqual([]);
	});
});
