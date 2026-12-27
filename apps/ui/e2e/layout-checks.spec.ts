import { expect, test } from '@playwright/test';
import { layoutOffenders } from './support/layout';

// The sweep's own checks: `data-scroll-x` excuses only a box that really scrolls sideways.

const strip = (overflow: string) => `
	<div data-scroll-x style="width:200px;overflow-x:${overflow};white-space:nowrap">
		<button style="width:320px">Длинная кнопка</button>
	</div>`;

async function offenders(page: import('@playwright/test').Page, overflow: string) {
	await page.setContent(`<body style="margin:0">${strip(overflow)}</body>`);
	const found = await layoutOffenders(page, []);
	return found.flatMap((f) => f.offenders);
}

test('a strip that scrolls sideways on purpose is not reported', async ({ page }) => {
	expect(await offenders(page, 'auto')).toEqual([]);
});

test('data-scroll-x on a box that cuts instead of scrolling is still checked', async ({ page }) => {
	const found = await offenders(page, 'hidden');
	expect(found.length).toBeGreaterThan(0);
	expect(found.join('\n')).toMatch(/wider inside/);
});

test('обход различает переполнение, обрезку, наложение, размер шрифта и ширину', async ({
	page
}) => {
	await page.setContent(`<html style="font-size:16px" data-width="lg"><body>
		<div id="bar" style="position:relative;width:300px;height:40px">
			<button style="position:absolute;left:0">Первый</button>
			<button style="position:absolute;left:2px">Второй</button>
		</div>
		<div style="width:50px;overflow:hidden">
			<button style="width:90px;white-space:nowrap;overflow:hidden">Обрезанная подпись кнопки</button>
		</div>
	</body></html>`);
	const results = await layoutOffenders(page, [page.locator('#bar'), page.locator('#missing')], {
		rootPx: 24,
		band: 'xs'
	});
	expect(results.map((result) => result.offenders.join('\n'))).toEqual([
		expect.stringContaining('wider inside'),
		expect.stringContaining('is cut by'),
		expect.stringMatching(/overlaps.*\n.*bar not found:.*missing/s),
		expect.stringContaining('the label is cut'),
		expect.stringContaining('font-size 16px, expected 24px\n<html> data-width lg, expected xs')
	]);
});
