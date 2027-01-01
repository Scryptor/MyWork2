import { readFile } from 'node:fs/promises';
import {
	expect,
	test as base,
	type APIRequestContext,
	type Locator,
	type Page,
	type Response
} from '@playwright/test';
import type { DocumentPages } from '$api/DocumentPages';
import type { DocumentTemplate } from '$api/DocumentTemplate';
import type { AppSettings } from '$api/AppSettings';
import type { DocumentTermsInfo } from '$api/DocumentTermsInfo';
import type { TermsGroup } from '$api/TermsGroup';
import { createOrder, patchOrder, tinyPng, uniq, uniqPhone } from './support/api';
import { pdfPageCount } from './support/pdf';
import { mod } from './support/ui';
import { allBlocks, blocks, fetchTemplate, openPanels, props } from './support/templates';

import { ownOrigin } from './support/fresh';

// Название, реквизиты и ссылки общие для мастерской. У каждого браузера отдельная база.
const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('firmSettings', browserName))
});

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

const FIELDS = {
	status_url: 'Сайт для проверки статуса заказа',
	firm_phone: 'Телефон сервиса',
	firm_details: 'Адрес и часы работы',
	firm_legal_details: 'Реквизиты',
	intake_terms: 'Условия приёма',
	issue_terms: 'Условия выдачи',
	client_part_warranty: 'Оговорка о запчасти клиента'
} as const;
type Field = keyof typeof FIELDS;

async function currentSettings(request: APIRequestContext): Promise<AppSettings> {
	const response = await request.get('/api/v1/settings');
	expect(response.ok()).toBe(true);
	return (await response.json()) as AppSettings;
}

function contract(s: AppSettings, group: TermsGroup, text: string, formatted: boolean) {
	const field = `${group}_terms` as const;
	return {
		[field]: text,
		[`${field}_guard`]: {
			expected: { text: s[field], formatted: s[`${field}_formatted`] },
			formatted
		}
	};
}

async function restoreTerms(request: APIRequestContext, before: AppSettings, rest: object = {}) {
	const current = await currentSettings(request);
	const data = {
		...rest,
		...contract(current, 'intake', before.intake_terms, before.intake_terms_formatted),
		...contract(current, 'issue', before.issue_terms, before.issue_terms_formatted)
	};
	expect((await request.patch('/api/v1/settings', { data })).ok()).toBe(true);
}

const section = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
async function openFields(page: Page) {
	for (const name of [
		'Фирма и реквизиты',
		'Условия приёма',
		'Условия выдачи',
		'Запчасть клиента',
		'Ссылки и QR-коды'
	]) {
		await section(page, name).click();
	}
}

const fieldOf = (page: Page, f: Field) =>
	page.getByRole('textbox', { name: FIELDS[f], exact: true });

test('название сохраняется после перезагрузки, подсказки объясняют печать названия и валюты', async ({
	page,
	request
}) => {
	const before = (await currentSettings(request)).firm_name;
	const name = uniq('Сервис');
	try {
		await page.goto('/settings/general');
		const field = page.getByRole('textbox', { name: 'Название сервиса' });
		await expect(field).toBeEnabled();
		const saved = page.waitForResponse(
			(r) => r.url().endsWith('/api/v1/settings') && r.request().method() === 'PATCH'
		);
		await field.fill(name);
		expect((await saved).ok()).toBe(true);
		await expect(page.getByRole('status').filter({ hasText: 'Сохранено' })).toBeVisible();
		await page.reload();
		await expect(field).toHaveValue(name);
		await page.getByRole('button', { name: 'Что такое «Название сервиса»' }).click();
		const hint = page.getByRole('dialog', { name: 'Название сервиса', exact: true });
		await expect(hint).toContainText('в шапке актов');
		await page.keyboard.press('Escape');
		await page.getByRole('button', { name: 'Что такое «Валюта»' }).click();
		const currency = page.getByRole('dialog', { name: 'Валюта', exact: true });
		await expect(currency).toContainText('«руб.»');
	} finally {
		expect((await request.patch('/api/v1/settings', { data: { firm_name: before } })).ok()).toBe(
			true
		);
	}
});

test('the details and the terms are saved as they are typed and are there after a reload', async ({
	page,
	request
}) => {
	const before = await currentSettings(request);
	const mark = uniq('Реквизиты');
	const values: Record<Field, string> = {
		status_url: 'https://service.example',
		firm_phone: '+7 900 000-00-01',
		firm_details: `${mark}\nг. Энск, ул. Мастеров, 5\nЕжедневно 10–20`,
		firm_legal_details: `ИП ${mark}, ИНН 000000000000`,
		intake_terms: `${mark}: устройство принято без вскрытия.\nСрок ремонта — до 45 дней.`,
		issue_terms: `${mark}: устройство получено, претензий нет.`,
		client_part_warranty: `${mark}. Сервис отвечает за качество установки.`
	};
	try {
		await page.goto('/settings/documents');
		await expect(page.getByRole('heading', { name: 'Документы и реквизиты' })).toBeVisible();
		await expect(
			page
				.getByRole('navigation', { name: 'Разделы настроек' })
				.getByRole('link', { name: 'Документы и реквизиты' })
		).toHaveAttribute('aria-current', 'page');
		await openFields(page);
		for (const f of Object.keys(FIELDS) as Field[]) {
			await expect(fieldOf(page, f)).toBeEnabled();
			await fieldOf(page, f).fill(values[f]);
		}
		// The last one is saved when it is left, without waiting for the pause.
		await fieldOf(page, 'client_part_warranty').blur();
		await expect
			.poll(async () => {
				const s = await currentSettings(request);
				return Object.fromEntries((Object.keys(FIELDS) as Field[]).map((f) => [f, s[f]]));
			})
			.toEqual(values);
		await expect(page.getByRole('status').filter({ hasText: 'Сохранено' })).toBeVisible();

		await page.reload();
		await openFields(page);
		for (const f of Object.keys(FIELDS) as Field[]) {
			await expect(fieldOf(page, f)).toHaveValue(values[f]);
		}
	} finally {
		const restore = Object.fromEntries((Object.keys(FIELDS) as Field[]).map((f) => [f, before[f]]));
		await restoreTerms(request, before, restore);
	}
});

test('чужая правка договора не теряется, телефон сохраняется независимо', async ({
	page,
	request
}) => {
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const before = await currentSettings(request);
	const path = '/api/v1/settings';
	const local = uniq('Мой договор');
	const remote =
		'  <p>' +
		uniq('Версия на сервере') +
		'</p>\r\n' +
		'Условия обслуживания\r\n'.repeat(38) +
		'Последняя строка  ';
	const shown = remote.replaceAll('\r\n', '\n');
	const newer = uniq('Ещё одна правка');
	const phone = uniqPhone();
	const field = fieldOf(page, 'intake_terms');
	const compare = page.getByRole('textbox', { name: 'Условия приёма на сервере' });
	const patch = async (text: string) => {
		const data = contract(await currentSettings(request), 'intake', text, false);
		expect((await request.patch(path, { data })).ok()).toBe(true);
	};
	const pending = Promise.withResolvers<void>();
	const release = Promise.withResolvers<void>();
	await page.route('**/api/v1/settings', async (route) => {
		const r = route.request();
		if (r.method() === 'PATCH' && r.postDataJSON().intake_terms === local) {
			pending.resolve();
			await release.promise;
		}
		await route.continue();
	});
	try {
		await page.goto('/settings/documents');
		await section(page, 'Условия приёма').click();
		await field.fill(local);
		await section(page, 'Условия приёма').click();
		await pending.promise;
		await patch(remote);
		release.resolve();
		const compareButton = section(page, 'Сравнить версии');
		await expect(compareButton).toBeVisible();
		await expect(section(page, 'Условия приёма')).toHaveAttribute('aria-expanded', 'false');
		await compareButton.press('Enter');
		await expect(compare).toHaveValue(shown);
		await page.getByRole('switch', { name: 'Условия приёма с нумерацией и припиской' }).focus();
		await page.keyboard.press('Tab');
		await expect(compare).toBeFocused();
		await expect(compare).not.toBeEditable();
		// После Tab WebKit ещё может прокручивать страницу до нового поля.
		await expect(compare).toBeInViewport();
		await expect
			.poll(() => compare.evaluate((el) => el.scrollHeight - el.clientHeight))
			.toBeGreaterThan(0);
		const modifier = await mod(page);
		const scrollTop = () => compare.evaluate((el) => el.scrollTop);
		// После Tab Chromium на Linux показывает конец поля. В режиме чтения Ctrl+Home
		// может переместить курсор без прокрутки. Задаём начало перед проверкой PageDown.
		await compare.evaluate((el: HTMLTextAreaElement) => {
			el.setSelectionRange(0, 0);
			el.scrollTop = 0;
		});
		await expect.poll(scrollTop).toBe(0);
		await expect(compare).toBeFocused();
		await page.keyboard.press('PageDown');
		await expect.poll(scrollTop).toBeGreaterThan(0);
		await page.keyboard.press(modifier + '+KeyA');
		expect(
			await compare.evaluate((el: HTMLTextAreaElement) =>
				el.value.slice(el.selectionStart, el.selectionEnd)
			)
		).toBe(shown);
		await page.keyboard.press('Backspace');
		await page.keyboard.press('KeyX');
		await expect(compare).toHaveValue(shown);
		await expect(field).toHaveValue(local);
		await section(page, 'Фирма и реквизиты').click();
		await fieldOf(page, 'firm_phone').fill(phone);
		await fieldOf(page, 'firm_phone').blur();
		await expect.poll(async () => (await currentSettings(request)).firm_phone).toBe(phone);
		await expect(field).toHaveValue(local);
		expect((await currentSettings(request)).intake_terms).toBe(remote);
		// Новый конфликт после сравнения не даёт молча заменить ещё более свежий текст.
		await patch(newer);
		const overwrite = page.getByRole('button', { name: 'Сохранить мою версию' });
		const retried = page.waitForRequest((r) => r.url().endsWith(path) && r.method() === 'PATCH');
		await overwrite.click();
		expect((await retried).postDataJSON().intake_terms_guard.expected).toEqual({
			text: remote,
			formatted: false
		});
		await expect(compare).toHaveValue(newer);
		await expect(field).toHaveValue(local);
		await overwrite.click();
		await expect(compare).toHaveCount(0);
		await expect.poll(async () => (await currentSettings(request)).intake_terms).toBe(local);
		await expect(page.getByRole('status').filter({ hasText: 'Сохранено' })).toBeVisible();

		await patch(remote);
		await field.fill(uniq('Локальный черновик'));
		await field.blur();
		await expect(compare).toHaveValue(shown);
		await page.getByRole('button', { name: 'Принять версию сервера' }).click();
		await expect(field).toHaveValue(shown);
		await expect(compare).toHaveCount(0);
		await page.reload();
		await section(page, 'Условия приёма').click();
		await expect(field).toHaveValue(shown);
		expect(errors).toEqual([]);
	} finally {
		release.resolve();
		await restoreTerms(request, before, { firm_phone: before.firm_phone });
	}
});

for (const group of ['intake', 'issue'] as const) {
	test(
		'переход в другой раздел сохраняет черновик при конфликте — ' + group,
		async ({ page, request }) => {
			const before = await currentSettings(request);
			const remote = uniq('Другой договор');
			const local = uniq('Моя редакция');
			const field = group === 'intake' ? 'intake_terms' : 'issue_terms';
			const pending = Promise.withResolvers<void>();
			const release = Promise.withResolvers<void>();
			const general = page
				.getByRole('navigation', { name: 'Разделы настроек' })
				.getByRole('link', { name: 'Общие', exact: true });
			await page.route('**/api/v1/settings', async (route) => {
				if (route.request().method() !== 'PATCH') return route.continue();
				const response = await route.fetch();
				pending.resolve();
				await release.promise;
				await route.fulfill({ response });
			});
			try {
				await page.goto('/settings/documents');
				await section(page, FIELDS[field]).click();
				await expect(fieldOf(page, field)).toHaveValue(before[field]);
				const data = contract(before, group, remote, false);
				expect((await request.patch('/api/v1/settings', { data })).ok()).toBe(true);
				await fieldOf(page, field).fill(local);
				await fieldOf(page, field).blur();
				await pending.promise;
				if (group === 'intake') {
					// Уходим во время запроса. Решение сервера ещё не видно.
					await general.click();
					release.resolve();
				} else {
					release.resolve();
					await expect(
						page.getByRole('textbox', { name: FIELDS[field] + ' на сервере' })
					).toHaveValue(remote);
					await general.click();
				}
				await expect(
					page.getByText('Сначала выберите, какую версию договора оставить')
				).toBeVisible();
				await expect(page).toHaveURL(/\/settings\/documents$/);
				await expect(fieldOf(page, field)).toHaveValue(local);
				await page.getByRole('button', { name: 'Принять версию сервера' }).click();
				await general.click();
				await expect(page).toHaveURL(/\/settings\/general$/);
				expect((await currentSettings(request))[field]).toBe(remote);
			} finally {
				release.resolve();
				await restoreTerms(request, before);
			}
		}
	);
}

test('при недоступности сервера можно остаться с черновиком или выйти без сохранения', async ({
	page,
	request
}) => {
	const before = await currentSettings(request);
	const draft = uniq('Черновик без связи');
	const general = page
		.getByRole('navigation', { name: 'Разделы настроек' })
		.getByRole('link', { name: 'Общие', exact: true });
	await page.route('**/api/v1/settings', (route) =>
		route.request().method() === 'PATCH' ? route.abort('failed') : route.continue()
	);
	await page.goto('/settings/documents');
	await section(page, 'Условия выдачи').click();
	await fieldOf(page, 'issue_terms').fill(draft);
	await general.click();
	const dialog = page.getByRole('alertdialog');
	await expect(dialog).toBeVisible();
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await expect(fieldOf(page, 'issue_terms')).toHaveValue(draft);
	await section(page, 'Условия выдачи').click();
	await expect(fieldOf(page, 'issue_terms')).toBeHidden();
	await section(page, 'Условия выдачи').click();
	await expect(fieldOf(page, 'issue_terms')).toHaveValue(draft);
	await general.click();
	await dialog.getByRole('button', { name: 'Не сохранять' }).click();
	await expect(page).toHaveURL(/\/settings\/general$/);
	expect((await currentSettings(request)).issue_terms).toBe(before.issue_terms);
});

test('смена оформления через переключатель сохраняет старый HTML, пробелы и CRLF', async ({
	page,
	request
}) => {
	const before = await currentSettings(request);
	const raw = '  <p>' + uniq('Выдача') + '</p>\r\nПродолжение  ';
	const data = contract(before, 'issue', raw, false);
	try {
		expect((await request.patch('/api/v1/settings', { data })).ok()).toBe(true);
		await page.goto('/settings/documents');
		await section(page, 'Условия выдачи').click();
		const style = page.getByRole('switch', { name: 'Условия выдачи с нумерацией и припиской' });
		await expect(fieldOf(page, 'issue_terms')).toHaveValue(raw.replace('\r\n', '\n'));
		await style.check();
		await expect(page.getByRole('status').filter({ hasText: 'Сохранено' })).toBeVisible();
		const now = await currentSettings(request);
		expect(now.issue_terms).toBe(raw);
		expect(now.issue_terms_formatted).toBe(true);
		await page.reload();
		await section(page, 'Условия выдачи').click();
		await expect(style).toBeChecked();
	} finally {
		await restoreTerms(request, before);
	}
});

test('общий значок ссылки виден в акте выдачи, отключение сохраняется только в блоке', async ({
	page,
	request
}) => {
	const before = await currentSettings(request);
	const initial = await fetchTemplate(request, 'issue_act');
	const row = page.getByRole('group', { name: 'Яндекс Карты', exact: true });
	const trigger = row.getByRole('button', { name: /Значок QR-кода/ });
	const icon = async () =>
		(await currentSettings(request)).firm_links.find((l) => l.id === 'yandex_maps')?.qr_icon;
	const blockIcon = async () => {
		const { template } = await fetchTemplate(request, 'issue_act');
		const body = allBlocks(template).find(
			(b) => b.body.type === 'qr' && b.body.link === '{ссылка.yandex_maps}'
		)?.body;
		expect(body?.type).toBe('qr');
		return body?.type === 'qr' ? body.qr_icon : null;
	};
	const openQr = async () => {
		await openPanels(page);
		await blocks(page)
			.getByRole('button', { name: /^QR-код · Яндекс Карты/ })
			.first()
			.click();
	};
	try {
		await page.goto('/settings/documents');
		await section(page, 'Ссылки и QR-коды').click();
		await row.getByRole('textbox', { name: 'Адрес', exact: true }).fill('https://example.org/maps');
		await trigger.click();
		await row.getByRole('radio', { name: 'Яндекс Карты' }).check();
		await expect.poll(icon).toBe('yandex_maps');
		await page.reload();
		await section(page, 'Ссылки и QR-коды').click();
		await expect(trigger).toHaveAccessibleName(/Яндекс Карты/);
		await trigger.click();
		await expect(row.getByRole('radio', { name: 'Яндекс Карты' })).toBeChecked();
		await row.getByLabel('Файл значка QR-кода').setInputFiles({
			name: 'maps.png',
			mimeType: 'image/png',
			buffer: tinyPng()
		});
		await page.getByRole('link', { name: 'Изменить шаблон: Акт выдачи', exact: true }).click();
		await openQr();
		const shared = props(page).getByRole('radio', { name: 'Из настроек ссылки' });
		await expect(shared).toBeChecked();
		await expect(shared).toHaveAccessibleDescription('Свой значок');
		const uploaded = await icon();
		expect(uploaded).toMatch(/^png:iVBOR/);
		expect((await fetchTemplate(request, 'issue_act')).version).toBe(initial.version);
		const plain = props(page).getByRole('radio', { name: 'Без значка' });
		await plain.check();
		await expect.poll(blockIcon).toBe('none');
		await page.reload();
		await openQr();
		await expect(plain).toBeChecked();
		expect(await icon()).toBe(uploaded);
		await shared.check();
		await expect.poll(blockIcon).toBeUndefined();
	} finally {
		const current = await fetchTemplate(request, 'issue_act');
		if (current.version !== initial.version) {
			await expect(
				await request.put('/api/v1/document-templates/issue_act', {
					data: { template: initial.template, version: current.version }
				})
			).toBeOK();
		}
		await expect(
			await request.patch('/api/v1/settings', { data: { firm_links: before.firm_links } })
		).toBeOK();
	}
});

test('firm links: builtins, own link, switch off', async ({ page, request }) => {
	const before = await currentSettings(request);
	const address = `https://t.me/example_${uniq()}`;
	const own = `ВКонтакте ${uniq()}`;
	const row = (name: string) => page.getByRole('group', { name, exact: true });
	try {
		await page.goto('/settings/documents');
		await section(page, 'Ссылки и QR-коды').click();
		for (const name of ['Яндекс Карты', '2ГИС', 'Telegram', 'MAX']) {
			await expect(row(name)).toBeVisible();
			await expect(row(name).getByRole('button', { name: 'Удалить ссылку' })).toHaveCount(0);
		}

		const telegram = row('Telegram').getByRole('textbox', { name: 'Адрес', exact: true });
		await telegram.fill('t.me/example');
		await telegram.blur();
		await expect(page.getByText('Нужна ссылка целиком, с https://')).toBeVisible();
		await telegram.fill(address);
		await telegram.blur();
		await expect(page.getByText('Нужна ссылка целиком, с https://')).toHaveCount(0);

		await page.getByRole('button', { name: 'Добавить ссылку' }).click();
		const added = row('Новая ссылка');
		await added.getByRole('textbox', { name: 'Название', exact: true }).fill(own);
		await row(own)
			.getByRole('textbox', { name: 'Адрес', exact: true })
			.fill('https://vk.com/example');
		await row(own).getByRole('textbox', { name: 'Адрес', exact: true }).blur();
		await expect(row(own).getByRole('button', { name: 'Удалить ссылку' })).toBeVisible();

		await row('2ГИС').getByRole('switch', { name: 'Включена' }).uncheck();
		await expect(page.getByRole('status').filter({ hasText: 'Сохранено' })).toBeVisible();

		await expect
			.poll(async () => {
				const links = (await currentSettings(request)).firm_links;
				return [
					links.find((l) => l.id === 'telegram')?.url,
					links.find((l) => l.name === own)?.url,
					links.find((l) => l.id === '2gis')?.enabled
				];
			})
			.toEqual([address, 'https://vk.com/example', false]);

		await page.reload();
		await section(page, 'Ссылки и QR-коды').click();
		await expect(row('Telegram').getByRole('textbox', { name: 'Адрес', exact: true })).toHaveValue(
			address
		);
		await expect(row(own).getByRole('textbox', { name: 'Адрес', exact: true })).toHaveValue(
			'https://vk.com/example'
		);
		await expect(row('2ГИС').getByRole('switch', { name: 'Включена' })).not.toBeChecked();
		await expect(row('Яндекс Карты').getByRole('button', { name: 'Удалить ссылку' })).toHaveCount(
			0
		);
	} finally {
		const restore = { firm_links: before.firm_links };
		expect((await request.patch('/api/v1/settings', { data: restore })).ok()).toBe(true);
	}
});

test.describe('«Печать» in a browser', () => {
	const labelSize = (page: Page) => page.getByRole('radiogroup', { name: 'Размер наклейки' });

	test('размер наклейки и разрешение синхронизируются между вкладками и сохраняются', async ({
		page,
		context
	}) => {
		const second = await context.newPage();
		await page.goto('/settings/print');
		await second.goto('/settings/print');
		await expect(labelSize(second)).toBeVisible();
		await labelSize(page).getByRole('radio', { name: 'Свой' }).check({ force: true });
		await page.getByRole('textbox', { name: 'Ширина, мм' }).fill('68');
		await expect(second.getByRole('textbox', { name: 'Ширина, мм' })).toHaveValue('68');
		await page.getByRole('textbox', { name: 'Высота, мм' }).fill('50,5');
		await expect(second.getByRole('textbox', { name: 'Высота, мм' })).toHaveValue('50,5');
		await second.reload();
		await expect(labelSize(second).getByRole('radio', { name: 'Свой' })).toBeChecked();
		await expect(second.getByRole('textbox', { name: 'Ширина, мм' })).toHaveValue('68');
		await expect(second.getByRole('textbox', { name: 'Высота, мм' })).toHaveValue('50,5');
		await second.getByRole('radio', { name: '600' }).check({ force: true });
		await expect(page.getByRole('radio', { name: '600' })).toBeChecked();
		await labelSize(second).getByRole('radio', { name: '40 × 30 мм' }).check({ force: true });
		await expect(labelSize(page).getByRole('radio', { name: '40 × 30 мм' })).toBeChecked();
		await second.close();
		await page.reload();
		await expect(labelSize(page).getByRole('radio', { name: '40 × 30 мм' })).toBeChecked();
		await expect(page.getByRole('radio', { name: '600' })).toBeChecked();
	});
});

test('acts_first_on_document_settings', async ({ page }) => {
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	await page.goto('/settings/documents');
	const acts = page.getByRole('list', { name: 'Акты' });
	const intake = section(page, 'Условия приёма');
	const actions = acts.getByRole('button').or(acts.getByRole('link'));
	await expect(acts.getByRole('listitem')).toHaveCount(5);
	await expect(actions).toHaveCount(10);
	await expect(intake).toHaveAttribute('aria-expanded', 'false');
	const checkActions = async () => {
		for (const action of await actions.all()) {
			await expect(action).toBeInViewport({ ratio: 1 });
			expect(
				await action.evaluate(
					(el) =>
						el.scrollWidth <= el.clientWidth &&
						[...el.querySelectorAll('span')].every((s) => s.scrollWidth <= s.clientWidth)
				)
			).toBe(true);
		}
	};
	await checkActions();
	expect((await acts.boundingBox())!.x).toBeLessThan((await intake.boundingBox())!.x);
	await intake.press('Enter');
	await expect(fieldOf(page, 'intake_terms')).toBeEditable();
	await intake.press('Enter');
	await expect(fieldOf(page, 'intake_terms')).toBeHidden();
	await intake.press('Enter');
	await expect(fieldOf(page, 'intake_terms')).toBeEditable();
	await section(page, 'Условия выдачи').press('Space');
	await expect(fieldOf(page, 'issue_terms')).toBeEditable();
	await fieldOf(page, 'issue_terms').focus();
	await checkActions();
	expect(errors).toEqual([]);
	await page.setViewportSize({ width: 375, height: 812 });
	await expect(page.locator('html')).toHaveAttribute('data-width', 'xs');
	await expect(intake).toHaveAttribute('aria-expanded', 'true');
	expect((await acts.boundingBox())!.y).toBeLessThan((await intake.boundingBox())!.y);
	for (const action of await actions.all()) {
		const box = (await action.boundingBox())!;
		expect(box.x).toBeGreaterThanOrEqual(0);
		expect(box.x + box.width).toBeLessThanOrEqual(375);
	}
	expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
	await section(page, 'Фирма и реквизиты').click();
	await expect(fieldOf(page, 'firm_details')).toBeVisible();
	await section(page, 'Запчасть клиента').click();
	await expect(fieldOf(page, 'client_part_warranty')).toBeVisible();
	expect(errors).toEqual([]);
});

test('типовой договор можно прочитать, отменить и восстановить только для выдачи', async ({
	page,
	request
}) => {
	const before = await currentSettings(request);
	const original = uniq('Моя выдача');
	const data = contract(before, 'issue', original, false);
	const changes: unknown[] = [];
	try {
		expect((await request.patch('/api/v1/settings', { data })).ok()).toBe(true);
		page.on('request', (r) => {
			if (r.url().endsWith('/api/v1/settings') && r.method() === 'PATCH')
				changes.push(r.postDataJSON());
		});
		const info = await request.get('/api/v1/document-terms');
		const { standard } = (await info.json()) as DocumentTermsInfo;
		await page.goto('/settings/documents');
		await section(page, 'Условия выдачи').click();
		const restore = section(page, 'Вернуть типовой текст');
		const dialog = page.getByRole('alertdialog');
		await restore.click();
		await expect(dialog.getByRole('textbox')).toHaveValue(standard.text);
		await expect(dialog).toContainText(/тариф/i);
		await dialog.getByRole('button', { name: 'Отмена' }).click();
		await expect(fieldOf(page, 'issue_terms')).toHaveValue(original);
		expect(changes).toEqual([]);
		await restore.click();
		await dialog.getByRole('button', { name: 'Восстановить' }).click();
		await expect(dialog).toBeHidden();
		await expect(fieldOf(page, 'issue_terms')).toHaveValue(standard.text);
		await expect(section(page, 'Условия выдачи')).toHaveAttribute('aria-expanded', 'true');
		expect(changes).toEqual([
			{
				issue_terms: standard.text,
				issue_terms_guard: {
					expected: { text: original, formatted: false },
					formatted: standard.formatted
				}
			}
		]);
		const now = await currentSettings(request);
		expect(now.intake_terms).toBe(before.intake_terms);
		expect(now.issue_terms).toBe(standard.text);
		expect(now.issue_terms_formatted).toBe(standard.formatted);
	} finally {
		await restoreTerms(request, before);
	}
});

test('«Изменить» с клавиатуры дожидается сохранения телефона, при сбое даёт остаться с правкой', async ({
	page,
	request
}) => {
	const before = await currentSettings(request);
	const phone = uniqPhone();
	const entered = Promise.withResolvers<void>();
	const release = Promise.withResolvers<void>();
	let offline = true;
	await page.route('**/api/v1/settings', async (route) => {
		if (route.request().method() !== 'PATCH') return route.continue();
		if (offline) return route.abort('failed');
		entered.resolve();
		await release.promise;
		return route.continue();
	});
	try {
		await page.goto('/settings/documents');
		await section(page, 'Фирма и реквизиты').click();
		await fieldOf(page, 'firm_phone').fill(phone);
		const edit = page.getByRole('link', { name: 'Изменить шаблон: Акт приёма', exact: true });
		await edit.press('Enter');
		const dialog = page.getByRole('alertdialog');
		await expect(dialog).toContainText('Телефон сервиса');
		await dialog.getByRole('button', { name: 'Отмена' }).click();
		await expect(fieldOf(page, 'firm_phone')).toHaveValue(phone);
		offline = false;
		await edit.press('Enter');
		await entered.promise;
		await expect(page).toHaveURL(/\/settings\/documents$/);
		release.resolve();
		await expect(page).toHaveURL(/\/templates\/intake_act$/);
		expect((await currentSettings(request)).firm_phone).toBe(phone);
	} finally {
		release.resolve();
		expect(
			(await request.patch('/api/v1/settings', { data: { firm_phone: before.firm_phone } })).ok()
		).toBe(true);
	}
});

test.describe('пять актов с полным договором', () => {
	const forms = [
		['intake_act', 'Акт приёма'],
		['issue_act', 'Акт выдачи'],
		['warranty_intake_act', 'Акт приёма по гарантии'],
		['warranty_issue_act', 'Акт выдачи после гарантии'],
		['blank_intake_act', 'Пустой акт приёма']
	] as const;

	async function checkPair(pending: Promise<Response>, editor: boolean) {
		const response = await pending;
		expect(response.status()).toBe(200);
		const pages = (await response.json()) as DocumentPages;
		expect(pages.width_mm).toBeCloseTo(297, 1);
		expect(pages.height_mm).toBeCloseTo(210, 1);
		expect(pages.dpi).toBe(110);
		expect(pages.pages).toHaveLength(1);
		expect(pages.layout).toBe('two_across');
		expect(pages.split_acts).toBe(0);
		expect(pages.standard_fallback).toBe(false);
		expect(pages.barcode_text_only).toBe(false);
		if (editor) {
			expect(pages.editor_pages).toHaveLength(1);
			const sheet = pages.editor_pages![0]!;
			expect(sheet.issues).toEqual([]);
			for (const role of ['service', 'client']) {
				const parts = sheet.regions.filter((r) => r.role === role).map((r) => r.part);
				expect(parts).toContain('signature_left');
				expect(parts).toContain('signature_right');
			}
		}
		return pages.pages[0]!;
	}

	async function xmm(target: Locator) {
		await expect(target).toBeVisible();
		return target.evaluate((button) => {
			const image = button.closest('figure')!.querySelector('img')!.getBoundingClientRect();
			return ((button.getBoundingClientRect().left - image.left) * 297) / image.width;
		});
	}

	for (const [kind, name] of forms) {
		test(name, async ({ page, request }) => {
			test.setTimeout(60_000);
			const blank = kind === 'blank_intake_act';
			const before = await currentSettings(request);
			const terms = kind.endsWith('issue_act') ? before.issue_terms : before.intake_terms;
			const lines = terms.split('\n');
			expect(lines).toHaveLength(13);
			lines.forEach((line, i) => expect(line.startsWith(i + 1 + '. ')).toBe(true));
			expect(lines[9]).toContain('*Правила');
			const path = '/api/v1/document-templates/' + kind;
			const get = async () => (await (await request.get(path)).json()) as DocumentTemplate;
			const initial = await get();
			expect(initial.custom).toBe(false);
			const graphics = initial.template.blocks.flatMap((b) =>
				b.body.type === 'columns' ? b.body.columns.flat() : [b]
			);
			expect(graphics.filter((b) => b.body.type === 'barcode')).toHaveLength(blank ? 0 : 1);
			const logo = '/api/v1/settings/logo';
			expect((await request.get(logo + '/info')).status()).toBe(404);
			const client = uniq('Заказчик');
			const order = blank ? null : await createOrder(request, { clientName: client });
			if (order)
				await patchOrder(request, order.id, {
					received_at: '2026-11-01T09:00:00',
					issued_at: '2026-11-01T12:00:00',
					work_done: 'Замена разъёма'
				});
			const link = 'https://example.test/' + uniq('service');
			const firm_links = before.firm_links.map((l) =>
				l.id === 'yandex_maps' ? { ...l, url: link, enabled: true } : l
			);
			const preview = (id?: number) =>
				page.waitForResponse(
					(response) =>
						response.url().endsWith(path + '/preview') &&
						response.request().postDataJSON().order_id === id
				);
			const sheet = page.getByRole('region', { name: 'Превью' }).getByRole('figure');
			const code = sheet.getByRole('button', {
				name: blank ? /QR-код.*клиента/ : /Штрихкод.*клиента/
			});
			try {
				await expect(await request.patch('/api/v1/settings', { data: { firm_links } })).toBeOK();
				await expect(await request.put(logo, { data: tinyPng() })).toBeOK();
				await page.goto('/settings/documents');
				const first = preview();
				await page.getByRole('link', { name: 'Изменить шаблон: ' + name, exact: true }).click();
				await checkPair(first, true);
				await expect(sheet.getByRole('button', { name: /Логотип/ })).toHaveCount(2);
				await expect(sheet.getByRole('button', { name: /QR-код/ })).toHaveCount(2);
				await expect(sheet.getByRole('button', { name: /Штрихкод/ })).toHaveCount(blank ? 0 : 2);
				await expect(sheet.getByRole('button', { name: /Условия обслуживания/ })).toHaveCount(2);
				const start = await xmm(code);
				const delta = blank ? 4 : 1;
				await code.click();
				const save = page.getByRole('button', { name: 'Сохранить', exact: true });
				for (let i = 0; i < delta; i++) {
					await page.keyboard.press('Shift+ArrowLeft');
					await expect(save).toBeEnabled();
				}
				const saved = await xmm(code);
				expect(Math.abs(start - saved - delta)).toBeLessThanOrEqual(0.1);
				await save.click();
				await expect(save).toBeHidden();
				const confirmed = await get();
				expect(confirmed.version).toBe(initial.version + 1);
				const reopened = preview();
				await page.reload();
				let editorPng = await checkPair(reopened, true);
				expect(Math.abs((await xmm(code)) - saved)).toBeLessThanOrEqual(0.1);
				const choose = page.getByRole('combobox', { name: 'Заказ для примера' });
				if (order) {
					const selected = preview(order.id);
					await choose.fill(client);
					await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
					editorPng = await checkPair(selected, true);
					expect(Math.abs((await xmm(code)) - saved)).toBeLessThanOrEqual(0.1);
				} else await expect(choose).toHaveCount(0);

				const documentPath =
					(order ? '/api/v1/orders/' + order.id : '/api/v1') + '/documents/' + kind;
				const responseFor = (format: string) =>
					page.waitForResponse((r) => {
						const url = new URL(r.url());
						return url.pathname === documentPath && url.searchParams.get('format') === format;
					});
				await page.goto(order ? '/orders/' + order.id : '/settings/documents');
				const printed = responseFor('png');
				if (order) {
					await page.getByRole('main').getByRole('button', { name: 'Печать', exact: true }).click();
					await page
						.getByRole('menuitem', {
							name: kind === 'intake_act' ? /2 акта.*Для клиента и сервиса/ : name,
							exact: true
						})
						.click();
				} else await section(page, 'Образец: ' + name).click();
				const dialog = page.getByRole('dialog', {
					name: order ? name + ' · № ' + order.id : name,
					exact: true
				});
				const png = await checkPair(printed, false);
				expect(png === editorPng, 'Редактор и предпросмотр показывают одинаковый растр').toBe(true);
				const image = dialog.getByRole('img', { name: 'Страница 1 из 1' });
				await expect(image).toBeVisible();
				await expect
					.poll(() => image.evaluate((img: HTMLImageElement) => img.naturalWidth))
					.toBeGreaterThan(0);
				const file = page.waitForEvent('download');
				const pdfResponse = responseFor('pdf');
				await dialog.getByRole('button', { name: 'Сохранить PDF' }).click();
				expect((await pdfResponse).headers()['x-mw-split-acts']).toBe('0');
				const pdf = await readFile(await (await file).path());
				expect(pdf.subarray(0, 5).toString()).toBe('%PDF-');
				expect(pdfPageCount(pdf)).toBe(1);
				expect(await get()).toEqual(confirmed);
			} finally {
				const current = await get();
				const restored = await request.put(path, {
					data: { template: initial.template, version: current.version }
				});
				const deleted = await request.delete(logo, {
					headers: { 'Content-Type': 'application/json' }
				});
				const settings = await request.patch('/api/v1/settings', {
					data: { firm_links: before.firm_links }
				});
				await expect(restored).toBeOK();
				expect(deleted.status()).toBe(204);
				await expect(settings).toBeOK();
				expect((await get()).custom).toBe(false);
				expect((await currentSettings(request)).firm_links).toEqual(before.firm_links);
			}
		});
	}
});
