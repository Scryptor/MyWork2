import { expect, type APIRequestContext, type Page } from '@playwright/test';
import type { AppSettings } from '$api/AppSettings';
import type { TemplatePreview } from '$api/TemplatePreview';
import type { TermsDraft } from '$api/TermsDraft';
import { createOrder, uniq } from './support/api';
import { fetchTemplate, props, restoreStandard, templateTest, textsOf } from './support/templates';
import { mod, orderPanel } from './support/ui';

const test = templateTest('templateInput');

test.describe('ввод на листе', () => {
	const kind = 'intake_act';
	const endpoint = '/api/v1/document-templates/' + kind;
	const preview = (page: Page) => page.getByRole('region', { name: 'Превью' });
	const pick = (page: Page, name: RegExp) =>
		preview(page).getByRole('figure').getByRole('button', { name }).last();
	const input = (page: Page) => preview(page).getByRole('textbox');
	const save = (page: Page) =>
		page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
	const contract = (page: Page) => pick(page, /договор_приёма.*клиента/);
	const heading = (page: Page) => pick(page, /Текст · Акт приёма.*клиента/);
	const settings = async (request: APIRequestContext) =>
		(await (await request.get('/api/v1/settings')).json()) as AppSettings;
	async function setTerms(
		request: APIRequestContext,
		group: 'intake' | 'issue',
		text: string,
		formatted: boolean
	) {
		const current = await settings(request);
		const field = `${group}_terms` as const;
		const response = await request.patch('/api/v1/settings', {
			data: {
				[field]: text,
				[`${field}_guard`]: {
					expected: { text: current[field], formatted: current[`${field}_formatted`] },
					formatted
				}
			}
		});
		expect(response.ok(), await response.text()).toBe(true);
	}
	async function start(page: Page) {
		const writes: string[] = [];
		page.on('request', (r) => {
			if (r.method() === 'PUT' && r.url().endsWith(endpoint)) writes.push('PUT');
			if (r.method() === 'PATCH' && r.url().endsWith('/api/v1/settings')) writes.push('PATCH');
		});
		await page.goto('/templates/' + kind);
		return writes;
	}
	test.afterEach(({ request }) => restoreStandard(request, kind));

	test('Esc в диалоге, меню файла и масштабе не отменяет черновик свойств', async ({ page }) => {
		const writes = await start(page);
		await heading(page).click();
		await preview(page).getByRole('button', { name: 'Править на листе' }).click();
		const field = props(page).getByRole('textbox', { name: 'Текст', exact: true });
		const mine = uniq('Заголовок');
		await field.fill(mine);
		await page.getByRole('link', { name: 'Документы и реквизиты' }).first().click();
		const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await question.getByRole('button', { name: 'Остаться' }).press('Escape');
		await expect(question).toBeHidden();
		await expect(field).toHaveValue(mine);
		for (const menu of [
			page.getByRole('button', { name: 'Файл', exact: true }),
			preview(page).getByRole('combobox', { name: 'Масштаб' })
		]) {
			await menu.click();
			await expect(menu).toHaveAttribute('aria-expanded', 'true');
			await page.keyboard.press('Escape');
			await expect(menu).toHaveAttribute('aria-expanded', 'false');
			await expect(field).toHaveValue(mine);
		}
		await field.press('Escape');
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual([]);
	});
	test('текст и оформление обеих копий подтверждаются вместе', async ({ page, request }) => {
		const before = await fetchTemplate(request, kind);
		const writes = await start(page);
		await heading(page).dblclick();
		const field = input(page);
		await expect(field).toBeFocused();
		await expect(field).toHaveValue('Акт приёма № {заказ.номер} от {документ.дата}');
		await expect(preview(page).getByRole('img', { name: 'Результат подстановки' })).toBeVisible();
		const text = uniq('Новый акт') + ' № {заказ.номер}';
		// Кнопка доступна только после проверки черновика сервером. Ответ
		// по первой редакции заголовка не подтверждает новое оформление.
		const previewOf = (formatted: boolean) =>
			page.waitForResponse((response) => {
				if (!response.url().endsWith(endpoint + '/preview')) return false;
				const { template } = response.request().postDataJSON() as TemplatePreview;
				return template.blocks.some(
					({ body, print }) =>
						body.type === 'text' &&
						body.text === text &&
						(!formatted || (body.size_pt === 12 && !body.frame && print?.before_mm === 1.5))
				);
			});
		const edited = previewOf(false);
		await field.fill(text);
		await field.press('ArrowLeft');
		expect((await edited).ok()).toBe(true);
		await expect(save(page)).toBeEnabled();
		await expect(field).toBeFocused();
		expect(await field.evaluate((e) => (e as HTMLTextAreaElement).selectionStart)).toBe(
			text.length - 1
		);
		await expect(
			preview(page).getByRole('figure').getByRole('button', { pressed: true })
		).toHaveCount(2);
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		await expect(props(page).getByRole('textbox', { name: 'Текст', exact: true })).toHaveValue(
			text
		);
		const size = props(page).getByRole('textbox', { name: 'Размер, пт' });
		await size.fill('12');
		await props(page).getByRole('switch', { name: 'В рамке' }).click();
		const formatted = previewOf(true);
		await props(page).getByRole('textbox', { name: 'Отступ перед блоком, мм' }).fill('1,5');
		await size.fill('123');
		await expect(save(page)).toBeDisabled();
		await size.fill('12');
		expect((await formatted).ok()).toBe(true);
		await expect(save(page)).toBeEnabled();
		expect(writes).toEqual([]);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT']);
		const after = await fetchTemplate(request, kind);
		expect(after.template.blocks).toContainEqual(
			expect.objectContaining({
				body: expect.objectContaining({ text, size_pt: 12, frame: false }),
				print: expect.objectContaining({ before_mm: 1.5 })
			})
		);
		await page.getByRole('button', { name: 'Отменить', exact: true }).click();
		await expect
			.poll(async () => (await fetchTemplate(request, kind)).template)
			.toEqual(before.template);
	});
	test('общий договор после Enter и Esc отправляет только выбранную пару', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		try {
			const writes = await start(page);
			await contract(page).press('Enter');
			const field = input(page);
			await expect(field).toBeFocused();
			await expect(field).toHaveValue(before.intake_terms);
			await expect(page.getByText(/Текст подставляется в .*Акт приёма/)).toBeVisible();
			await field.fill(uniq('Временный текст'));
			await field.press('Escape');
			await expect(save(page)).toBeHidden();
			await contract(page).dblclick();
			await expect(field).toHaveValue(before.intake_terms);
			const mine = uniq('Условия');
			await field.fill(mine);
			await field.press('End');
			await field.press('Enter');
			await field.pressSequentially('2. Конец');
			await expect(field).toHaveValue(mine + '\n2. Конец');
			const back = page.getByRole('link', { name: 'Документы и реквизиты' }).first();
			await back.click();
			const dialog = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
			await dialog.getByRole('button', { name: 'Остаться' }).press('Escape');
			await expect(dialog).toBeHidden();
			await expect(field).toHaveValue(mine + '\n2. Конец');
			await expect(save(page)).toBeEnabled();
			expect(writes).toEqual([]);
			const sent = page.waitForRequest((r) => r.method() === 'PATCH');
			await save(page).click();
			expect((await sent).postDataJSON()).toEqual({
				intake_terms: mine + '\n2. Конец',
				intake_terms_guard: {
					expected: { text: before.intake_terms, formatted: before.intake_terms_formatted },
					formatted: before.intake_terms_formatted
				}
			});
			await expect(save(page)).toBeHidden();
			await contract(page).press('Enter');
			await expect(field).toHaveValue(mine + '\n2. Конец');
			await field.press('Escape');
			expect(writes).toEqual(['PATCH']);
			expect((await settings(request)).issue_terms).toBe(before.issue_terms);
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
		}
	});
	test('замена выражения в свойствах после паузы меняет группу всех частей', async ({
		page,
		request
	}) => {
		const writes = await start(page);
		await contract(page).click();
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		const field = props(page).getByRole('textbox', { name: 'Текст', exact: true });
		await field.fill('{фирма.');
		await expect.poll(() => writes.length).toBe(1);
		await field.pressSequentially('договор_выдачи}');
		await expect.poll(() => writes.length).toBe(2);
		const after = await fetchTemplate(request, kind);
		expect(
			after.template.blocks.filter((b) => b.print?.terms).map((b) => b.print!.terms!.group)
		).toEqual(['issue', 'issue', 'issue']);
		await pick(page, /договор_выдачи.*клиента/).press('Enter');
		await expect(input(page)).toHaveAccessibleName('Условия выдачи');
		await input(page).press('Escape');
		expect(writes).toEqual(['PUT', 'PUT']);
	});
	test('после 403 в свойствах ввод доступен для копирования без автоматического PUT', async ({
		page
	}) => {
		const writes = await start(page);
		await heading(page).click();
		await preview(page).getByRole('button', { name: 'Править на листе' }).click();
		const mine = uniq('Заголовок') + ' {заказ.номер}';
		await props(page).getByRole('textbox', { name: 'Текст', exact: true }).fill(mine);
		await props(page).getByRole('textbox', { name: 'Размер, пт' }).fill('10');
		await page.route('**/api/v1/auth/me', (route) => route.abort(), { times: 1 });
		await page.route(
			'**' + endpoint,
			(route) =>
				route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права', fields: [] }
				}),
			{ times: 1 }
		);
		await save(page).click();
		const recovery = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
		await expect(recovery).toHaveValue(mine);
		await expect(recovery).not.toBeEditable();
		await recovery.focus();
		await recovery.press('ControlOrMeta+a');
		expect(await recovery.evaluate((el) => (el as HTMLTextAreaElement).selectionEnd)).toBe(
			mine.length
		);
		await recovery.press('Escape');
		await expect(recovery).toHaveValue(mine);
		await expect(save(page)).toBeDisabled();
		await page.getByRole('button', { name: 'Проверить права' }).click();
		await expect(save(page)).toBeEnabled();
		expect(writes).toEqual(['PUT']);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT', 'PUT']);
	});
	test('исходник Typst с листа требует подтверждения после исправления диагностики', async ({
		page,
		request
	}) => {
		const before = await fetchTemplate(request, kind);
		const template = {
			...before.standard,
			blocks: [{ copies: 'both', body: { type: 'typst_code', code: '#text[Блок]' } }]
		};
		expect(
			(await request.put(endpoint, { data: { template, version: before.version } })).ok()
		).toBe(true);
		const writes = await start(page);
		await pick(page, /Typst-код.*клиента/).dblclick();
		const code = props(page).getByRole('textbox', { name: 'Typst-код' });
		await expect(code).toBeFocused();
		await expect(code).toHaveValue('#text[Блок]');
		await code.fill('#unknownVar');
		await expect(code).toHaveAttribute('aria-invalid', 'true');
		await expect(save(page)).toBeDisabled();
		await code.fill('#text[Проверено]');
		await expect(save(page)).toBeEnabled();
		await expect(code).not.toHaveAttribute('aria-invalid', 'true');
		expect(writes).toEqual([]);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT']);
		expect((await fetchTemplate(request, kind)).template.blocks[0]!.body).toEqual({
			type: 'typst_code',
			code: '#text[Проверено]'
		});
	});

	test('выражение на листе переживает скрытие, при пустом договоре приёма остаются все части выдачи', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		try {
			const writes = await start(page);
			await contract(page).click();
			await preview(page).getByRole('button', { name: 'Изменить подстановку' }).click();
			const field = input(page);
			await expect(field).toHaveValue('{фирма.договор_приёма}');
			await field.fill('');
			await expect(save(page)).toBeEnabled();
			await expect(field).toBeFocused();
			await field.pressSequentially('{Фирма.Договор_Выдачи}');
			await save(page).click();
			await expect(save(page)).toBeHidden();
			expect(writes).toEqual(['PUT']);
			const template = (await fetchTemplate(request, kind)).template;
			expect(
				template.blocks.filter((b) => b.print?.terms).map((b) => b.print!.terms!.group)
			).toEqual(['issue', 'issue', 'issue']);
			await setTerms(request, 'intake', '', false);
			await page.reload();
			await expect(pick(page, /Условия обслуживания.*клиента/)).toBeVisible();
			await expect(pick(page, /С комплектацией.*клиента/)).toBeVisible();
			await pick(page, /Договор_Выдачи.*клиента/).press('Enter');
			await expect(input(page)).toHaveValue(before.issue_terms);
			await input(page).press('Escape');
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
		}
	});

	test('в ячейке с двумя договорами доступна только явная правка выбранной группы', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		const initial = await fetchTemplate(request, kind);
		const first = uniq('Общие при приёме');
		const second = uniq('Общие при выдаче');
		const source = 'Приём {ФиРма.ДоГоВоР_ПРИЕМА}\nВыдача {фирма.договор_выдачи}';
		try {
			await setTerms(request, 'intake', first, true);
			await setTerms(request, 'issue', second, false);
			const template = {
				...initial.template,
				blocks: [
					{
						copies: 'both',
						body: {
							type: 'fields',
							grid: true,
							rows: [{ label: 'Договоры', value: source, hide_if_empty: false, bold: false }]
						}
					},
					{ copies: 'both', body: { type: 'typst_code', code: '#text[Блок]' } }
				]
			};
			expect(
				(await request.put(endpoint, { data: { template, version: initial.version } })).ok()
			).toBe(true);
			const drafts: TermsDraft[] = [];
			page.on('request', (r) => {
				if (r.url().endsWith('/preview')) {
					const draft = (r.postDataJSON() as { terms_draft?: TermsDraft }).terms_draft;
					if (draft) drafts.push(draft);
				}
			});
			const writes = await start(page);
			const target = pick(page, /Значение.*Договоры.*клиента/);
			await target.press('Enter');
			await expect(input(page)).toHaveValue(source);
			await expect(
				preview(page).getByRole('button', { name: /Изменить общий договор/ })
			).toHaveCount(2);
			await input(page).press('Escape');
			expect(drafts).toEqual([]);
			await target.click();
			await preview(page)
				.getByRole('button', { name: /Изменить общий договор.*выдачи/ })
				.click();
			const field = props(page).getByRole('textbox', { name: 'Условия выдачи', exact: true });
			await expect(field).toHaveValue(second);
			await expect(page.getByText(/Свой код Typst.*договор/)).toBeVisible();
			const next = uniq('Новый текст');
			await field.fill(next);
			await props(page)
				.getByRole('switch', { name: /Условия выдачи с нумерацией/ })
				.click();
			await expect(save(page)).toBeEnabled();
			expect(drafts.at(-1)).toEqual({ group: 'issue', value: { text: next, formatted: true } });
			expect(drafts.every((d) => d.group === 'issue')).toBe(true);
			expect(writes).toEqual([]);
			await save(page).click();
			await expect(save(page)).toBeHidden();
			await expect(target).toBeVisible();
			expect(writes).toEqual(['PATCH']);
			const after = await settings(request);
			expect(after.intake_terms).toBe(first);
			expect(after.issue_terms).toBe(next);
			expect(after.issue_terms_formatted).toBe(true);
			expect((await fetchTemplate(request, kind)).template).toEqual(template);
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
			await setTerms(request, 'issue', before.issue_terms, before.issue_terms_formatted);
		}
	});

	test('после пропавшего ответа PATCH возврат многострочного договора требует сравнения', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		try {
			const original = '  <p>Первые</p>\r\nВторые\r\n';
			await setTerms(request, 'intake', original, false);
			const writes = await start(page);
			await contract(page).press('Enter');
			const field = input(page);
			await expect(field).toHaveValue(original.replaceAll('\r', ''));
			const mine = uniq('Новые') + '\n2. Вторая строка';
			await field.fill(mine);
			let lost = false;
			await page.route('**/api/v1/settings', async (route) => {
				if (lost || route.request().method() !== 'PATCH') return route.continue();
				lost = true;
				expect((await route.fetch()).ok()).toBe(true);
				await route.abort('failed');
			});
			await save(page).click();
			await expect.poll(async () => (await settings(request)).intake_terms).toBe(mine);
			await expect(save(page)).toBeEnabled();
			await expect(field).toHaveValue(mine);
			await field.fill(original.replaceAll('\r', ''));
			await save(page).click();
			const compare = page.getByRole('button', { name: 'Сравнить версии' });
			await compare.click();
			const dialog = page.getByRole('dialog', { name: 'Сравнить версии' });
			await expect(dialog.getByRole('textbox', { name: 'Сохранено в мастерской' })).toHaveValue(
				mine
			);
			await dialog.getByRole('button', { name: 'Остаться' }).press('Escape');
			await expect(field).toHaveValue(original.replaceAll('\r', ''));
			await compare.click();
			await dialog.getByRole('button', { name: 'Оставить моё' }).click();
			await save(page).click();
			await expect(save(page)).toBeHidden();
			expect(writes).toEqual(['PATCH', 'PATCH', 'PATCH']);
			expect((await settings(request)).intake_terms).toBe(original);
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
		}
	});

	test('значение из заказа не попадает в поле, экспорт и повтор после сбоя PUT', async ({
		page,
		request
	}) => {
		const client = uniq('Образцов');
		const order = await createOrder(request, { clientName: client });
		const writes = await start(page);
		const combo = page.getByRole('combobox', { name: 'Заказ для примера' });
		const rendered = page.waitForRequest(
			(r) => r.url().endsWith('/preview') && r.postDataJSON().order_id === order.id
		);
		await combo.fill(client);
		await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
		await rendered;
		await pick(page, /Значение.*Клиент.*клиента/).dblclick();
		const field = input(page);
		await expect(field).toHaveValue('{клиент.фио}');
		await expect(preview(page).getByRole('img', { name: 'Результат подстановки' })).toBeVisible();
		const value = 'Получатель {клиент.фио}';
		await field.fill(value);
		await page.route('**' + endpoint, (r) => r.abort('failed'), { times: 1 });
		await save(page).click();
		await expect(save(page)).toBeEnabled();
		await expect(field).toHaveValue(value);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT', 'PUT']);
		const stored = (await fetchTemplate(request, kind)).template;
		expect(JSON.stringify(stored)).toContain(value);
		expect(JSON.stringify(stored)).not.toContain(client);
		const file = await request.get(endpoint + '/file');
		expect(file.ok()).toBe(true);
		expect(await file.text()).not.toContain(client);
		expect(decodeURIComponent(page.url())).not.toContain(client);
		expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(client);
	});
	test('после 403 в предпросмотре договора повтор доступен целиком после проверки прав', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		const writes = await start(page);
		await contract(page).press('Enter');
		await expect(save(page)).toBeEnabled();
		const mine = before.intake_terms + '\n' + uniq('Дополнение');
		await page.route('**/api/v1/auth/me', (route) => route.abort(), { times: 1 });
		await page.route(
			'**/preview',
			(route) =>
				route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права на изменение настроек', fields: [] }
				}),
			{ times: 1 }
		);
		await input(page).fill(mine);
		const copy = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
		await expect(copy).toHaveValue(mine);
		await expect(copy).not.toBeEditable();
		await expect(save(page)).toBeDisabled();
		const retry = preview(page).getByRole('button', { name: 'Повторить', exact: true });
		const access = page.getByRole('button', { name: 'Проверить права' });
		await expect(access).toBeEnabled();
		await expect.soft(retry).toBeDisabled({ timeout: 500 });
		await access.click();
		await expect(access).toBeHidden();
		await expect(retry).toBeEnabled();
		await expect(retry).toBeInViewport({ ratio: 0.99 });
		await retry.click();
		await expect(save(page)).toBeEnabled();
		await expect(input(page)).toHaveValue(mine);
		await input(page).press('Escape');
		expect(writes).toEqual([]);
	});
	test('узкое окно и последний лист не теряют каретку договора и правой подписи при смене картинки', async ({
		page,
		request
	}) => {
		const client = uniq('Образцов');
		const order = await createOrder(request, {
			clientName: client,
			malfunction: 'Неисправность '.repeat(450)
		});
		await page.setViewportSize({ width: 360, height: 720 });
		const writes = await start(page);
		const combo = page.getByRole('combobox', { name: 'Заказ для примера' });
		const rendered = page.waitForRequest(
			(r) => r.url().endsWith('/preview') && r.postDataJSON().order_id === order.id
		);
		await combo.fill(client);
		await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
		await rendered;
		await preview(page).getByRole('combobox', { name: 'Масштаб' }).click();
		await page.getByRole('option', { name: '150 %', exact: true }).click();
		const right = pick(page, /Подпись справа.*клиента/);
		await right.press('Enter');
		const field = input(page);
		await expect(field).toBeFocused();
		await expect(field).toHaveValue('Подпись исполнителя');
		await expect(field).toBeInViewport({ ratio: 0.98 });
		await field.fill('Ответственный');
		await expect(save(page)).toBeEnabled();
		await expect(field).toBeInViewport({ ratio: 0.98 });
		await field.press('Escape');
		await contract(page).press('Enter');
		await expect(field).toBeFocused();
		await expect(preview(page).getByRole('figure').nth(1)).toBeVisible();
		const before = await field.inputValue();
		await field.evaluate((el) => {
			const input = el as HTMLTextAreaElement;
			input.setSelectionRange(input.value.length, input.value.length);
		});
		await field.press('Enter');
		await field.pressSequentially('Конец');
		await expect(save(page)).toBeEnabled();
		await expect(field).toBeFocused();
		await expect(field).toHaveValue(before + '\nКонец');
		await expect(field).toBeInViewport({ ratio: 0.96 });
		const end = await field.evaluate((el) => {
			const input = el as HTMLTextAreaElement;
			return {
				origin: input.selectionStart,
				below: input.scrollHeight - input.scrollTop - input.clientHeight
			};
		});
		expect(end.origin).toBe(before.length + 6);
		expect(end.below).toBeLessThan(12);
		expect(
			await page.getByRole('main').evaluate((el) => el.scrollWidth - el.clientWidth)
		).toBeLessThanOrEqual(1);
		await field.press('Escape');
		expect(writes).toEqual([]);
	});

	test('после 403 в предпросмотре оформление не подменяет исходник с листа', async ({ page }) => {
		const writes = await start(page);
		await heading(page).press('Enter');
		const mine = uniq('Номер') + ' {заказ.номер}';
		await input(page).fill(mine);
		await expect(save(page)).toBeEnabled();
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		await page.route('**/api/v1/auth/me', (route) => route.abort(), { times: 1 });
		await page.route(
			'**/preview',
			(route) =>
				route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права', fields: [] }
				}),
			{ times: 1 }
		);
		await props(page).getByRole('switch', { name: 'Жирный' }).click();
		const recovery = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
		await expect(recovery).toHaveValue(mine);
		await expect(recovery).not.toBeEditable();
		await page.getByRole('button', { name: 'Проверить права' }).click();
		await preview(page).getByRole('button', { name: 'Повторить', exact: true }).click();
		await expect(input(page)).toHaveValue(mine);
		await input(page).press('Escape');
		await expect(recovery).toBeHidden();
		expect(writes).toEqual([]);
	});

	test('переход к договору из изменённого выражения ждёт актуального списка бланков', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		const writes = await start(page);
		await heading(page).press('Enter');
		const expression = 'См. {фирма.договор_выдачи}';
		await input(page).fill(expression);
		await expect(save(page)).toBeEnabled();
		await preview(page)
			.getByRole('button', { name: /Изменить общий договор.*выдачи/ })
			.click();
		const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		const gate = Promise.withResolvers<void>();
		const path = '**/api/v1/document-terms';
		await page.route(
			path,
			async (route) => {
				await gate.promise;
				await route.continue();
			},
			{ times: 1 }
		);
		try {
			const pending = page.waitForRequest(path);
			await question.getByRole('button', { name: 'Сохранить', exact: true }).click();
			await pending;
			await expect(question).toBeHidden();
			await expect(save(page)).toBeDisabled();
			expect(writes).toEqual(['PUT']);
		} finally {
			gate.resolve();
		}
		const field = props(page).getByRole('textbox', { name: 'Условия выдачи', exact: true });
		await expect(field).toBeFocused();
		await expect(field).toHaveValue(before.issue_terms);
		await expect(page.getByText(/Текст подставляется в .*«Акт приёма»/)).toBeVisible();
		await field.press('Escape');
		expect(writes).toEqual(['PUT']);
		expect(textsOf((await fetchTemplate(request, kind)).template)).toContain(expression);
	});

	test.describe('сохранность правки', () => {
		test('Esc закрывает поверх листа карточку заказа и не прерывает ввод IME', async ({
			page,
			request
		}) => {
			const order = await createOrder(request, { model: uniq('Панель') });
			const writes = await start(page);
			await heading(page).press('Enter');
			const field = input(page);
			const mine = uniq('Надпись');
			await field.fill(mine);
			await expect(save(page)).toBeEnabled();
			for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
				await field.dispatchEvent('keydown', { key: 'Escape', ...composing });
				await expect(field).toHaveValue(mine);
			}
			await page.keyboard.press((await mod(page)) + '+KeyF');
			const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
			await palette.getByRole('combobox').fill(String(order.id));
			await expect(palette.getByRole('option').first()).toContainText('№ ' + order.id);
			await page.keyboard.press('Enter');
			await expect(palette).toBeHidden();
			const panel = orderPanel(page, order.id);
			await expect(panel).toBeVisible();
			await panel.press('Escape');
			await expect(panel).toBeHidden();
			await expect(field).toHaveValue(mine);
			await field.press('Escape');
			await expect(save(page)).toBeHidden();
			expect(writes).toEqual([]);
		});

		for (const inline of [false, true])
			test(
				'при наборе ссылки оформление сохраняет три связи ' + (inline ? 'на листе' : 'в свойствах'),
				async ({ page, request }) => {
					const writes = await start(page);
					await contract(page).click();
					if (inline)
						await preview(page).getByRole('button', { name: 'Изменить подстановку' }).click();
					await page.getByRole('button', { name: 'Свойства', exact: true }).click();
					const field = inline
						? input(page)
						: props(page).getByRole('textbox', { name: 'Текст', exact: true });
					await field.fill('{фирма.');
					if (inline) await expect(save(page)).toBeEnabled();
					else await expect.poll(() => writes.length).toBe(1);
					await props(page).getByRole('switch', { name: 'Жирный', exact: true }).click();
					if (inline) await expect(save(page)).toBeEnabled();
					else await expect.poll(() => writes.length).toBe(2);
					await field.press('End');
					await field.pressSequentially('договор_выдачи}');
					if (inline) {
						await expect(save(page)).toBeEnabled();
						expect(writes).toEqual([]);
						await save(page).click();
						await expect(save(page)).toBeHidden();
						expect(writes).toEqual(['PUT']);
					} else await expect.poll(() => writes.length).toBe(3);
					const { template } = await fetchTemplate(request, kind);
					expect(
						template.blocks.filter((b) => b.print?.terms).map((b) => b.print!.terms!.group)
					).toEqual(['issue', 'issue', 'issue']);
				}
			);

		for (const mode of ['исходно без отступов', 'явный ноль'] as const)
			test(
				'обратная правка не перемещает клиентскую копию и не делает PUT · ' + mode,
				async ({ page, request }) => {
					const current = await fetchTemplate(request, kind);
					const template = current.presets.find((p) => p.name === 'Как в MyWork 2')!.template;
					const block = template.blocks.find((b) => b.body.type === 'text' && !b.print)!;
					if (block.body.type !== 'text') throw new Error('В образце нет заголовка');
					block.body.text = 'Проба отступов';
					if (mode === 'явный ноль')
						block.print = { band: false, keep_next: false, left_mm: 0, right_mm: 0, before_mm: 0 };
					expect(
						(await request.put(endpoint, { data: { template, version: current.version } })).ok()
					).toBe(true);
					const before = await fetchTemplate(request, kind);
					const writes = await start(page);
					const service = pick(page, /Текст · Проба отступов.*сервиса/);
					const client = pick(page, /Текст · Проба отступов.*клиента/);
					const x = () =>
						client.evaluate(
							(el) =>
								el.getBoundingClientRect().left - el.closest('figure')!.getBoundingClientRect().left
						);
					const left = await x();
					if (mode === 'исходно без отступов') {
						await service.press('Enter');
						await page.getByRole('button', { name: 'Свойства', exact: true }).click();
						const field = props(page).getByRole('textbox', { name: 'Отступ перед блоком, мм' });
						await field.fill('2,5');
						await expect(save(page)).toBeEnabled();
						await field.fill('');
						await field.blur();
						await expect(save(page)).toBeEnabled();
						await page.getByRole('button', { name: 'Свойства', exact: true }).click();
					} else {
						await service.click();
						await page.keyboard.press('ArrowDown');
						await expect(save(page)).toBeEnabled();
						await page.keyboard.press('ArrowUp');
						await expect(save(page)).toBeEnabled();
					}
					await save(page).click();
					await expect(save(page)).toBeHidden();
					await expect.poll(x).toBeCloseTo(left, 1);
					expect(writes).toEqual([]);
					expect(await fetchTemplate(request, kind)).toEqual(before);
				}
			);

		for (const inline of [true, false])
			test(
				'название строки и подпись сохраняют переносы ' + (inline ? 'на листе' : 'в свойствах'),
				async ({ page, request }) => {
					const { template, version } = await fetchTemplate(request, kind);
					const label = 'Название\nстроки';
					const right = 'Подпись\r\nисполнителя';
					template.blocks = [
						{
							copies: 'both',
							body: {
								type: 'fields',
								grid: true,
								rows: [{ label, value: 'Описание', hide_if_empty: false, bold: false }]
							}
						},
						{ copies: 'both', body: { type: 'signatures', left: 'Заказчик', right } }
					];
					expect((await request.put(endpoint, { data: { template, version } })).ok()).toBe(true);
					const writes = await start(page);
					for (const [region, name, source] of [
						[/Название · Строка 1.*клиента/, 'Название', label],
						[/Подпись справа.*клиента/, 'Справа', right.replaceAll('\r', '')]
					] as const) {
						await pick(page, region).press('Enter');
						await expect(input(page)).toBeFocused();
						if (!inline && !(await props(page).isVisible()))
							await page.getByRole('button', { name: 'Свойства', exact: true }).click();
						const field = inline
							? input(page)
							: props(page).getByRole('textbox', { name, exact: true });
						await field.focus();
						expect.soft(await field.inputValue()).toBe(source);
						await field.press('End');
						await field.evaluate((el) => {
							const node = el as HTMLTextAreaElement;
							node.setSelectionRange(node.value.length, node.value.length);
						});
						await page.keyboard.insertText('!');
						await field.press('Enter');
						await page.keyboard.insertText('Конец');
						await expect(save(page)).toBeEnabled();
						await expect(field).toBeFocused();
						await save(page).click();
						await expect(save(page)).toBeHidden();
					}
					const blocks = (await fetchTemplate(request, kind)).template.blocks;
					expect(blocks[0]!.body).toMatchObject({ rows: [{ label: label + '!\nКонец' }] });
					expect(blocks[1]!.body).toMatchObject({ right: 'Подпись\nисполнителя!\nКонец' });
					expect(writes).toEqual(['PUT', 'PUT']);
				}
			);

		test('403 оставляет доступными обе правки подписи', async ({ page }) => {
			const writes = await start(page);
			await pick(page, /Подпись слева.*клиента/).press('Enter');
			const first = uniq('Заказчик') + ' {клиент.фио}';
			const second = uniq('Подпись');
			await input(page).fill(first);
			await page.getByRole('button', { name: 'Свойства', exact: true }).click();
			await props(page).getByRole('textbox', { name: 'Справа', exact: true }).fill(second);
			await page.route('**/api/v1/auth/me', (r) => r.abort(), { times: 1 });
			await page.route(
				'**' + endpoint,
				(r) =>
					r.fulfill({
						status: 403,
						json: { code: 'forbidden', message: 'Нет права', fields: [] }
					}),
				{ times: 1 }
			);
			await save(page).click();
			const copy = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
			await expect(copy).toBeVisible();
			await expect(copy).not.toBeEditable();
			await copy.focus();
			await expect(copy).toBeFocused();
			await expect(copy).toHaveValue(first + '\n' + second);
			await copy.press('Escape');
			await expect(copy).toBeVisible();
			await page.getByRole('button', { name: 'Проверить права' }).click();
			await expect(input(page)).toHaveValue(first);
			await input(page).press('Escape');
			expect(writes).toEqual(['PUT']);
		});

		test('403 при автосохранении сохраняет для копирования оба поля обычных свойств', async ({
			page,
			request
		}) => {
			const writes = await start(page);
			await pick(page, /Подпись слева.*клиента/).click();
			await page.getByRole('button', { name: 'Свойства', exact: true }).click();
			const left = props(page).getByRole('textbox', { name: 'Слева', exact: true });
			const right = props(page).getByRole('textbox', { name: 'Справа', exact: true });
			await expect(save(page)).toBeHidden();
			await page.route('**/api/v1/auth/me', (r) => r.abort(), { times: 1 });
			await page.route(
				'**' + endpoint,
				(r) =>
					r.fulfill({
						status: 403,
						json: { code: 'forbidden', message: 'Нет права', fields: [] }
					}),
				{ times: 1 }
			);
			const first = uniq('Заказчик') + ' {клиент.фио}';
			const second = uniq('Исполнитель');
			await left.fill(first);
			await right.fill(second);
			const copy = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
			await expect(copy).toHaveValue(first + '\n' + second);
			await expect(copy).not.toBeEditable();
			await copy.focus();
			await expect(copy).toBeFocused();
			await page.getByRole('button', { name: 'Проверить права' }).click();
			await expect(copy).toBeHidden();
			await expect(left).toHaveValue(first);
			await expect(right).toHaveValue(second);
			expect(writes).toEqual(['PUT']);
			await page
				.getByRole('button', { name: 'Повторить', exact: true })
				.filter({ hasText: 'Повторить' })
				.click();
			await expect
				.poll(
					async () =>
						(await fetchTemplate(request, kind)).template.blocks.find(
							(b) => b.body.type === 'signatures'
						)?.body
				)
				.toMatchObject({ left: first, right: second });
			expect(writes).toEqual(['PUT', 'PUT']);
		});
	});
});
