import { expect, test as base } from '@playwright/test';
import type { AppSettings } from '$api/AppSettings';
import type { ErrorBody } from '$api/ErrorBody';
import { uniqPhone } from './support/api';
import { ownOrigin } from './support/fresh';

// The firm's logo («Настройки → Документы и реквизиты»): one per base, shared by every act. So the spec has
// a server of its own per engine (the two engines run at the same time) and puts the base back as it was.
const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('logo', browserName))
});

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

// A 1 × 1 PNG, as bytes of the test itself.
const PNG = Buffer.from(
	'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==',
	'base64'
);

test.afterEach(async ({ request }) => {
	const response = await request.delete('/api/v1/settings/logo', {
		headers: { 'Content-Type': 'application/json' }
	});
	expect([204, 404]).toContain(response.status());
});

test('uploads_and_removes_logo', async ({ page }) => {
	await page.goto('/settings/documents');
	await page.getByRole('button', { name: 'Логотип', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Логотип' })).toBeVisible();
	await expect(page.getByText('Логотип не загружен')).toBeVisible();

	await page.getByLabel('Файл логотипа').setInputFiles({
		name: 'logo.png',
		mimeType: 'image/png',
		buffer: PNG
	});
	const logo = page.getByRole('img', { name: 'Логотип сервиса' });
	await expect(logo).toBeVisible();
	await expect(logo).toHaveAttribute('src', /^blob:/);
	await expect
		.poll(() => logo.evaluate((el) => (el as HTMLImageElement).naturalWidth))
		.toBeGreaterThan(0);

	// The sample of the act is drawn with the logo.
	await page.getByRole('button', { name: 'Образец: Акт приёма', exact: true }).click();
	const preview = page.getByRole('dialog', { name: 'Образец · Акт приёма', exact: true });
	const sheet = preview.getByRole('img', { name: /^Страница 1 из \d+$/ });
	await expect(sheet).toBeVisible();
	await expect
		.poll(() => sheet.evaluate((el) => (el as HTMLImageElement).naturalWidth))
		.toBeGreaterThan(0);
	await page.keyboard.press('Escape');
	await expect(preview).toBeHidden();

	await page.getByRole('button', { name: 'Удалить', exact: true }).click();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Удалить', exact: true }).click();
	await expect(page.getByText('Логотип не загружен')).toBeVisible();
	await expect(logo).toHaveCount(0);
});

test('a file that is not a picture is refused with the server’s text', async ({ page }) => {
	await page.goto('/settings/documents');
	await page.getByRole('button', { name: 'Логотип', exact: true }).click();
	await page.getByLabel('Файл логотипа').setInputFiles({
		name: 'logo.txt',
		mimeType: 'text/plain',
		buffer: Buffer.from('not a picture')
	});
	await expect(page.getByRole('alert')).toBeVisible();
	await expect(page.getByText('Логотип не загружен')).toBeVisible();
});

test('после повтора записи телефона во время загрузки логотипа редактор открывается с первого клика', async ({
	page,
	request
}) => {
	const path = '/api/v1/settings';
	const initial = await request.get(path);
	expect(initial.ok()).toBe(true);
	const before = (await initial.json()) as AppSettings;
	const phone = uniqPhone();
	const logo = Promise.withResolvers<void>();
	const started = Promise.withResolvers<void>();
	const fail = Promise.withResolvers<void>();
	const writes: unknown[] = [];
	await page.route('**/api/v1/settings/logo', async (route) => {
		if (route.request().method() !== 'PUT') return route.continue();
		started.resolve();
		await logo.promise;
		await route.continue();
	});
	await page.route('**' + path, async (route) => {
		if (route.request().method() !== 'PATCH') return route.continue();
		writes.push(route.request().postDataJSON());
		if (writes.length > 1) return route.continue();
		await fail.promise;
		const error: ErrorBody = {
			code: 'unavailable',
			message: 'Нет связи',
			fields: [],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		};
		await route.fulfill({ status: 503, json: error });
	});
	try {
		await page.goto('/settings/documents');
		await page.getByRole('button', { name: 'Фирма и реквизиты', exact: true }).click();
		await page.getByRole('button', { name: 'Логотип', exact: true }).click();
		await page.getByLabel('Файл логотипа').setInputFiles({
			name: 'logo.png',
			mimeType: 'image/png',
			buffer: PNG
		});
		await started.promise;
		await page.getByRole('textbox', { name: 'Телефон сервиса' }).fill(phone);
		await page.getByRole('link', { name: 'Изменить шаблон: Акт приёма', exact: true }).click();
		// SvelteKit начинает переход после отрисовки кадра. До этого PATCH ждёт только blur.
		await page.evaluate(
			() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
		);
		fail.resolve();
		await page.getByRole('button', { name: 'Повторить', exact: true }).click();
		await expect(page.getByRole('status').filter({ hasText: /^Сохранено$/ })).toBeVisible();
		await expect(page).toHaveURL(/\/settings\/documents$/);
		logo.resolve();
		await expect(page).toHaveURL(/\/templates\/intake_act$/);
		await expect(page.getByRole('region', { name: 'Превью' })).toBeVisible();
		expect(writes).toEqual([{ firm_phone: phone }, { firm_phone: phone }]);
	} finally {
		fail.resolve();
		logo.resolve();
		const restored = await request.patch(path, { data: { firm_phone: before.firm_phone } });
		expect(restored.ok()).toBe(true);
	}
});

for (const edit of [false, true]) {
	for (const valid of [true, false]) {
		const action = edit ? 'Изменить' : 'Образец';
		test(
			'ожидание логотипа · ' + action + ' · ' + (valid ? 'успех' : 'отказ сервера'),
			async ({ page, request }) => {
				const path = '/api/v1/settings/logo';
				const release = Promise.withResolvers<void>();
				const started = Promise.withResolvers<void>();
				const order: string[] = [];
				await page.route('**' + path, async (route) => {
					if (route.request().method() !== 'PUT') return route.continue();
					started.resolve();
					await release.promise;
					await route.continue();
				});
				page.on('response', (r) => {
					if (r.url().endsWith(path) && r.request().method() === 'PUT')
						order.push('logo ' + r.status());
				});
				page.on('request', (r) => {
					const url = new URL(r.url());
					if (
						url.pathname.endsWith(edit ? '/document-templates/intake_act' : '/documents/intake_act')
					)
						order.push('open');
				});
				await page.goto('/settings/documents');
				const toggle = page.getByRole('button', { name: 'Логотип', exact: true });
				await toggle.click();
				await expect(page.getByText('Логотип не загружен')).toBeVisible();
				const target = edit
					? page.getByRole('link', { name: 'Изменить шаблон: Акт приёма', exact: true })
					: page.getByRole('button', { name: 'Образец: Акт приёма', exact: true });
				const preview = page.getByRole('dialog', { name: 'Образец · Акт приёма', exact: true });
				const file = { name: 'logo.png', mimeType: 'image/png', buffer: PNG };
				try {
					await page
						.getByLabel('Файл логотипа')
						.setInputFiles(valid ? file : { ...file, buffer: Buffer.from('bad') });
					await started.promise;
					await toggle.press('Enter');
					if (valid) await toggle.click();
					if (edit) await target.press('Enter');
					else await target.click();
					await expect(page).toHaveURL(/\/settings\/documents$/);
					await expect(preview).toBeHidden();
					expect(order).toEqual([]);
				} finally {
					release.resolve();
				}
				if (!valid) {
					const failure = 'Логотип — картинка PNG, JPEG или WebP';
					if (edit) {
						const dialog = page.getByRole('alertdialog');
						await expect(dialog).toContainText(failure);
						await dialog.getByRole('button', { name: 'Отмена' }).click();
						expect(order).toEqual(['logo 422']);
					} else {
						await expect(preview).toBeVisible();
						await expect(page.getByRole('status', { name: 'Уведомления' })).toContainText(failure);
						expect(order).toEqual(['logo 422', 'open']);
						await page.keyboard.press('Escape');
						await expect(preview).toBeHidden();
					}
					await expect(page.getByRole('status').filter({ hasText: failure }).first()).toBeVisible();
					await toggle.click();
					await page.getByLabel('Файл логотипа').setInputFiles(file);
					await expect(page.getByRole('img', { name: 'Логотип сервиса' })).toBeVisible();
					await target.click();
				}
				const shown = edit ? page.getByRole('region', { name: 'Превью' }) : preview;
				await expect(shown.getByRole('img', { name: /^Страница 1 из/ })).toBeVisible();
				expect(order.slice(-2)).toEqual(['logo 200', 'open']);
				if (edit)
					await expect(shown.getByRole('button', { name: /Логотип.*клиента/ })).toBeVisible();
				expect((await request.get(path + '/info')).ok()).toBe(true);
			}
		);
	}
}
