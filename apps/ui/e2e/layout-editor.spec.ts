import { expect, test, type Locator, type Page } from '@playwright/test';
import type { ScreenCase } from './support/layout';
import { previewTimeout } from './support/templates';
import {
	banner,
	layoutCases,
	layoutPoint,
	prepareLayout,
	scene,
	type IdleRevision
} from './support/layout-scenes';

// У актов лист открывается первым. В узком окне панели сменяют лист, в широком — стоят рядом.
async function templateEditorScenes(
	page: Page,
	c: ScreenCase,
	bars: Locator[],
	idleRevision: IdleRevision
) {
	await page.goto('/templates/intake_act');
	await expect(page.getByRole('region', { name: 'Превью' }).getByRole('img').first()).toBeVisible({
		timeout: previewTimeout
	});
	await scene(page, c, 'template-editor-preview', bars, idleRevision);
	const segments = page.getByRole('radiogroup', { name: 'Часть редактора' });
	const narrow = (await segments.count()) > 0;
	if (narrow) await segments.getByRole('radio', { name: 'Блоки' }).click({ force: true });
	else await page.getByRole('button', { name: 'Блоки', exact: true }).click();
	await expect(
		page
			.getByRole('region', { name: 'Блоки' })
			.getByRole('button', { name: 'Страница', exact: true })
	).toBeVisible();
	await scene(page, c, 'template-editor-blocks', bars, idleRevision);
	if (narrow) await segments.getByRole('radio', { name: 'Свойства' }).click({ force: true });
	else await page.getByRole('button', { name: 'Свойства', exact: true }).click();
	await expect(page.getByRole('region', { name: 'Свойства' })).toBeVisible();
	await scene(page, c, 'template-editor-properties', bars, idleRevision);
}

layoutCases((c) => {
	if (c.phone) return;
	test('редактор актов', async ({ page, request }) => {
		test.setTimeout(90_000);
		const { point } = await layoutPoint(request);
		const idleRevision = await prepareLayout(page, c, point);
		await templateEditorScenes(page, c, [banner(page)], idleRevision);
	});
});
