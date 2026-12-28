import { expect, test as base, type APIRequestContext, type Page } from '@playwright/test';
import type { Block } from '$api/Block';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentTemplate } from '$api/DocumentTemplate';
import type { Template } from '$api/Template';
import { ownOrigin } from './fresh';

// Файлы выполняются параллельно. У каждого собственная мастерская на каждом движке.
export function templateTest(kind: 'templates' | 'templateMovement' | 'templateInput') {
	const test = base.extend({
		baseURL: async ({ browserName }, use) => use(ownOrigin(kind, browserName))
	});
	const size = { width: 1280, height: 720 };
	test.use({ screen: size, viewport: size });
	return test;
}

export async function fileMenu(page: Page, action: 'Сохранить в файл…' | 'Загрузить из файла…') {
	await page.getByRole('button', { name: 'Файл', exact: true }).click();
	await page.getByRole('menuitem', { name: action }).click();
}

export async function pickFile(page: Page, file: string | Buffer) {
	const pending = page.waitForEvent('filechooser');
	await fileMenu(page, 'Загрузить из файла…');
	await (
		await pending
	).setFiles(
		typeof file === 'string'
			? file
			: {
					name: 'акт.mwtemplate',
					mimeType: 'application/json',
					buffer: file
				}
	);
}

export async function fetchTemplate(request: APIRequestContext, kind: DocumentKind) {
	const response = await request.get(`/api/v1/document-templates/${kind}`);
	expect(response.ok()).toBe(true);
	return (await response.json()) as DocumentTemplate;
}

export const textsOf = (t: Template): string[] =>
	t.blocks.flatMap((b) => {
		if (b.body.type === 'text') return [b.body.text];
		if (b.body.type === 'columns')
			return b.body.columns.flat().flatMap((i) => (i.body.type === 'text' ? [i.body.text] : []));
		return [];
	});

// До появления первого листа браузер загружает редактор, ждёт рендер и декодирует PNG.
// После правки в очереди может ещё строиться предыдущая версия.
export const previewTimeout = 15_000;

export const props = (page: Page) => page.getByRole('region', { name: 'Свойства' });
/** Все блоки по порядку, включая содержимое колонок. */
export const allBlocks = (t: Template): Block[] =>
	t.blocks.flatMap((b) => (b.body.type === 'columns' ? [b, ...b.body.columns.flat()] : [b]));

export const blocks = (page: Page) => page.getByRole('region', { name: 'Блоки' });

export async function openPanels(page: Page) {
	await page.getByRole('button', { name: 'Блоки', exact: true }).click();
	await page.getByRole('button', { name: 'Свойства', exact: true }).click();
}

/** Добавляем блок и ждём, пока редактор выберет его и покажет свойства. */
export async function addBlock(page: Page, type: string) {
	const trigger = blocks(page).getByRole('button', { name: 'Добавить блок' });
	await trigger.click();
	await page.getByRole('menuitem', { name: type, exact: true }).click();
	// Меню возвращает фокус на кнопку уже после появления свойств блока.
	// Если начать ввод раньше, WebKit может оставить исходное значение.
	await expect(trigger).toBeFocused();
	await expect(props(page).getByRole('heading', { name: type, exact: true })).toBeVisible();
}

// Между чтением и восстановлением стандарта может завершиться автосохранение.
// При конфликте версий повторяем запись с актуальной версией.
export async function restoreStandard(request: APIRequestContext, kind: DocumentKind) {
	await expect(async () => {
		const current = await fetchTemplate(request, kind);
		const response = await request.put(`/api/v1/document-templates/${kind}`, {
			data: { template: current.standard, version: current.version }
		});
		expect(response.status(), await response.text()).toBe(200);
	}).toPass({ timeout: 15_000 });
}
