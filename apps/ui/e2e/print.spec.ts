import fs from 'node:fs/promises';
import { expect, test, type Locator, type Page } from '@playwright/test';
import {
	createClient,
	fetchClient,
	createOrder,
	fetchOrder,
	fetchPayments,
	issueOnCredit,
	warrantyIntake,
	setStatus,
	patchOrder,
	statusId,
	uniq,
	uniqPhone
} from './support/api';
import { mod, orderPanel as panelOf } from './support/ui';
import { pdfPageCount } from './support/pdf';

// Printing from a browser (server of 4173: open mode, every right). A browser prints no document by
// itself: every one opens in the preview, its pages and «Сохранить PDF» with the server's file name. The
// browser's own printing of the page never opens from an order.
// Печать при приёме включена, как на новом компьютере. При выдаче действие выбирают каждый раз.
test.use({ storageState: { cookies: [], origins: [] } });

const previewOf = (page: Page, name: string) => page.getByRole('dialog', { name, exact: true });
const rowOf = (page: Page, id: number) =>
	page
		.getByRole('grid', { name: 'Заказы' })
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });

/** The list narrowed to the marker, and the order's panel from its row. */
async function openPanel(page: Page, marker: string, id: number) {
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
	await rowOf(page, id).getByRole('gridcell').nth(3).click();
	await expect(panelOf(page, id).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	return panelOf(page, id);
}

/** На экране 1280 × 720 оба элемента стоят в одной строке, первый слева от второго. */
async function expectBeside(control: Locator, button: Locator) {
	const [c, b] = await Promise.all([control.boundingBox(), button.boundingBox()]);
	expect(c).not.toBeNull();
	expect(b).not.toBeNull();
	expect(Math.abs(c!.y + c!.height / 2 - (b!.y + b!.height / 2))).toBeLessThan(b!.height / 2);
	expect(c!.x).toBeLessThan(b!.x);
}

/** A page of the document has come and is drawn (not a broken picture). */
async function expectPage(preview: ReturnType<typeof previewOf>, name = 'Страница 1 из 1') {
	const img = preview.getByRole('img', { name });
	await expect(img).toBeVisible();
	await expect(img).toHaveAttribute('src', /^blob:/);
	await expect
		.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth))
		.toBeGreaterThan(0);
}

/**
 * The browser's printing of the page, counted: `window.print`, and every Ctrl/⌘P the page let through
 * (not prevented: the browser would open its print dialog for it).
 */
async function watchBrowserPrinting(page: Page) {
	await page.addInitScript(() => {
		const w = window as unknown as { __printed: number; __ctrlP: boolean[] };
		w.__printed = 0;
		w.__ctrlP = [];
		window.print = () => void (w.__printed += 1);
		window.addEventListener('keydown', (e) => {
			if (e.code === 'KeyP' && (e.ctrlKey || e.metaKey))
				// After every listener of the page has had it.
				setTimeout(() => w.__ctrlP.push(e.defaultPrevented));
		});
	});
	return async () =>
		page.evaluate(() => {
			const w = window as unknown as { __printed: number; __ctrlP: boolean[] };
			return { printed: w.__printed, prevented: w.__ctrlP };
		});
}

test('выбор экземпляров акта приёма в панели и карточке сохраняется в PDF до закрытия', async ({
	page,
	request
}) => {
	const m = uniq('акт');
	const o = await createOrder(request, { model: m });
	for (const count of [1, 2]) {
		if (count === 2) await page.goto(`/orders/${o.id}`);
		const root = count === 1 ? await openPanel(page, m, o.id) : page.getByRole('main');
		await root.getByRole('button', { name: 'Печать', exact: true }).click();
		const group = page.getByRole('group', { name: 'Акт приёма', exact: true });
		await group
			.getByRole('menuitem', {
				name: count === 1 ? /1 акт.*Только для клиента/ : /2 акта.*Для клиента и сервиса/
			})
			.click();
		const preview = previewOf(page, `Акт приёма · № ${o.id}`);
		await expectPage(preview);
		await expect(preview.getByText(`Листов 1 · экземпляров ${count}`)).toBeVisible();
		const pdf = page.waitForRequest(
			(r) =>
				r.url().includes('/documents/intake_act?') &&
				new URL(r.url()).searchParams.get('format') === 'pdf'
		);
		const saving = page.waitForEvent('download');
		await preview.getByRole('button', { name: 'Сохранить PDF' }).click();
		expect(new URL((await pdf).url()).searchParams.get('intake_copies')).toBe(String(count));
		await saving;
		await page.keyboard.press('Escape');
		await expect(preview).toBeHidden();
		if (count === 1) {
			await page.keyboard.press(`${await mod(page)}+KeyP`);
			await expect(preview.getByText('Листов 1 · экземпляров 2')).toBeVisible();
		}
	}
});

test('«Печать ▾ → Предпросмотр…» shows the pages, «Сохранить PDF» saves the server’s file', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	const panel = await openPanel(page, m, o.id);
	await panel.getByRole('button', { name: 'Печать' }).click();
	const menu = page.getByRole('menu', { name: 'Печать' });
	await expect(menu.getByRole('menuitem')).toHaveText([
		/^\s*1 акт/,
		/^\s*2 акта/,
		'Акт выдачи',
		'Наклейка',
		'Предпросмотр…'
	]);
	await menu.getByRole('menuitem', { name: 'Предпросмотр…' }).click();

	const preview = previewOf(page, `Акт приёма · № ${o.id}`);
	await expectPage(preview);
	// A browser has no printer of its own: no «Печать» in the preview, the PDF is printed from a viewer.
	await expect(preview.getByRole('button', { name: 'Печать', exact: true })).toHaveCount(0);
	const saving = page.waitForEvent('download');
	await preview.getByRole('button', { name: 'Сохранить PDF' }).click();
	const pdf = await saving;
	expect(pdf.suggestedFilename()).toBe(`akt-priema-${o.id}.pdf`);
	const bytes = await fs.readFile((await pdf.path())!);
	expect(bytes.subarray(0, 5).toString()).toBe('%PDF-');

	// Another document of the order in the same preview.
	await preview.getByRole('combobox', { name: 'Документ' }).click();
	await page.getByRole('option', { name: 'Наклейка', exact: true }).click();
	await expect(preview).toBeHidden();
	await expectPage(previewOf(page, `Наклейка · № ${o.id}`));
	await page.keyboard.press('Escape');
	await expect(previewOf(page, `Наклейка · № ${o.id}`)).toBeHidden();
	// The panel is still there under it.
	await expect(panel).toBeVisible();
});

test('a two-page document saves only the checked page', async ({ page, request }) => {
	const m = uniq('M');
	// Один клиентский экземпляр. У коротких строк фиксированные переносы,
	// поэтому выход за границу первой страницы не зависит от ширины букв.
	const o = await createOrder(request, {
		model: m,
		malfunction: Array.from({ length: 32 }, (_, i) => `Проверка ${i + 1}`).join('\n')
	});
	const panel = await openPanel(page, m, o.id);
	await panel.getByRole('button', { name: 'Печать' }).click();
	await page
		.getByRole('group', { name: 'Акт приёма', exact: true })
		.getByRole('menuitem', { name: /1 акт.*Только для клиента/ })
		.click();

	const preview = previewOf(page, `Акт приёма · № ${o.id}`);
	await expectPage(preview, 'Страница 1 из 2');
	await expectPage(preview, 'Страница 2 из 2');
	const first = preview.getByRole('checkbox', { name: 'Страница 1', exact: true });
	const second = preview.getByRole('checkbox', { name: 'Страница 2', exact: true });
	await expect(first).toBeChecked();
	await expect(second).toBeChecked();
	await second.uncheck();

	const asked = page.waitForRequest(
		(r) =>
			new URL(r.url()).pathname === `/api/v1/orders/${o.id}/documents/intake_act` &&
			new URL(r.url()).searchParams.get('format') === 'pdf'
	);
	const saving = page.waitForEvent('download');
	await preview.getByRole('button', { name: 'Сохранить PDF' }).click();
	expect(new URL((await asked).url()).searchParams.get('pages')).toBe('1');
	const pdf = await fs.readFile((await (await saving).path())!);
	expect(pdf.subarray(0, 5).toString()).toBe('%PDF-');
	expect(pdfPageCount(pdf)).toBe(1);

	// None checked: nothing to save.
	await first.uncheck();
	await expect(preview.getByRole('button', { name: 'Сохранить PDF' })).toBeDisabled();
	await expect(preview.getByText('Отметьте страницы, которые нужно напечатать')).toBeVisible();
});

test('у длинного акта в PDF столько же страниц, сколько в предпросмотре', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, {
		model: m,
		malfunction: Array.from({ length: 1_000 }, (_, i) => 'Осмотр' + (i + 1)).join(' ')
	});
	const panel = await openPanel(page, m, o.id);
	await panel.getByRole('button', { name: 'Печать' }).click();
	await page
		.getByRole('menu', { name: 'Печать' })
		.getByRole('menuitem', { name: 'Предпросмотр…' })
		.click();
	const preview = previewOf(page, `Акт приёма · № ${o.id}`);
	const pages = preview.getByRole('img', { name: /^Страница \d+ из \d+$/ });
	await expect.poll(() => pages.count()).toBeGreaterThan(1);
	const count = await pages.count();
	expect(count % 2).toBe(0);
	await expect(
		preview.getByText('Два экземпляра не поместились на одном листе. Листов ' + count)
	).toBeVisible();
	await expectPage(preview, `Страница ${count} из ${count}`);
	const saving = page.waitForEvent('download');
	await preview.getByRole('button', { name: 'Сохранить PDF' }).click();
	const pdf = await fs.readFile((await (await saving).path())!);
	expect(pdfPageCount(pdf)).toBe(count);
	await expect(page.getByRole('status', { name: 'Уведомления' })).toContainText(
		'Два экземпляра не поместились на одном листе.'
	);
});

test('an issued order has the warranty acts too', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await patchOrder(request, o.id, {
		received_at: '2026-11-01T09:00:00',
		issued_at: '2026-11-01T12:00:00'
	});
	const panel = await openPanel(page, m, o.id);
	await panel.getByRole('button', { name: 'Печать' }).click();
	const menu = page.getByRole('menu', { name: 'Печать' });
	await expect(menu.getByRole('menuitem')).toHaveText([
		/^\s*1 акт/,
		/^\s*2 акта/,
		'Акт выдачи',
		'Наклейка',
		'Акт приёма по гарантии',
		'Акт выдачи после гарантии',
		'Предпросмотр…'
	]);
	await menu.getByRole('menuitem', { name: 'Акт выдачи после гарантии' }).click();
	await expectPage(previewOf(page, `Акт выдачи после гарантии · № ${o.id}`));
});

test('Ctrl/⌘P in the panel opens the intake act, not the browser’s printing', async ({
	page,
	request
}) => {
	const printing = await watchBrowserPrinting(page);
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	const panel = await openPanel(page, m, o.id);
	// From a field too.
	await panel.getByRole('textbox', { name: 'Неисправность' }).click();
	await page.keyboard.press(`${await mod(page)}+KeyP`);
	const preview = previewOf(page, `Акт приёма · № ${o.id}`);
	await expectPage(preview);
	// Over the preview the key does nothing more, and still not the browser’s printing.
	await page.keyboard.press(`${await mod(page)}+KeyP`);
	await expect.poll(async () => (await printing()).prevented).toEqual([true, true]);
	expect((await printing()).printed).toBe(0);
	await page.keyboard.press('Escape');
	await expect(preview).toBeHidden();
	await expect(panel).toBeVisible();
	// Esc gives the focus back where the key was pressed: typing goes on.
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toBeFocused();
});

test('Ctrl/⌘P on the card of an issued order opens its issue act', async ({ page, request }) => {
	const printing = await watchBrowserPrinting(page);
	const o = await createOrder(request, { model: uniq('M'), master: 'Тестов' });
	const filled = await patchOrder(request, o.id, {
		work_done: 'Замена разъёма',
		final_price: 150000
	});
	await issueOnCredit(request, filled);
	await page.goto(`/orders/${o.id}`);
	await expect(page.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	await page.keyboard.press(`${await mod(page)}+KeyP`);
	await expectPage(previewOf(page, `Акт выдачи · № ${o.id}`));
	expect(await printing()).toEqual({ printed: 0, prevented: [true] });
});

test.describe('intake', () => {
	const sheetOf = (page: Page) => page.getByRole('dialog', { name: 'Новый заказ' });

	async function fillIntake(page: Page) {
		await page.goto('/orders');
		await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
		await page.keyboard.press('n');
		const sheet = sheetOf(page);
		await expect(sheet.getByRole('combobox', { name: 'Телефон', exact: true })).toBeFocused();
		await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
		await sheet.getByRole('combobox', { name: 'ФИО', exact: true }).fill(`Тестов ${uniq('П')}`);
		await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
		await sheet.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
		await sheet.getByRole('combobox', { name: /^Модель/ }).fill('Модель 1');
		await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
		// В быстром браузере поля уже заполнены, пока панель ещё движется.
		// Сравниваем координаты кнопок только после окончания выезда.
		await sheet.evaluate(async (el) => {
			await Promise.all(el.getAnimations().map((animation) => animation.finished));
		});
		return sheet;
	}

	const menu = (page: Page) => page.getByRole('menu', { name: 'Варианты приёма' });
	const arrow = (page: Page) => sheetOf(page).getByRole('button', { name: 'Варианты приёма' });

	async function accept(page: Page, act: boolean, browserName: string, withSticker = false) {
		const sheet = await fillIntake(page);
		const submit = sheet.getByRole('button', { name: /^Принять/ });
		await expect(sheet.getByRole('switch')).toHaveCount(0);
		await expectBeside(submit, arrow(page));
		const tab = browserName === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab';
		await submit.focus();
		await page.keyboard.press(tab);
		await expect(arrow(page)).toBeFocused();
		if (withSticker || !act) {
			await page.keyboard.press('Enter');
			const sticker = menu(page).getByRole('menuitemcheckbox', { name: 'Наклейка' });
			await expect(sticker).not.toBeChecked();
			await sticker.focus();
			await page.keyboard.press('Space');
			await expect(sticker).toBeChecked();
			await menu(page)
				.getByRole('menuitem', { name: act ? /^1 акт/ : 'Без печати' })
				.click();
		} else await page.keyboard.press(`${await mod(page)}+Enter`);
		await expect(sheet).toBeHidden();
		const accepted = page.getByRole('status', { name: 'Уведомления' }).getByText(/^Принят № \d+$/);
		await expect(accepted).toBeVisible();
		return Number((await accepted.textContent())?.replace(/\D/g, ''));
	}

	for (const count of [1, 2]) {
		test(`пункт меню сразу принимает заказ и печатает выбранное число актов (${count})`, async ({
			page
		}) => {
			const sheet = await fillIntake(page);
			const posts: string[] = [];
			page.on('request', (r) => {
				if (r.method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders')
					posts.push(r.url());
			});
			await arrow(page).click();
			await expect(menu(page).getByRole('menuitemcheckbox', { name: 'Чек-лист' })).toHaveCount(0);
			await menu(page)
				.getByRole('menuitem', {
					name: count === 1 ? /1 акт.*Только для клиента/ : /2 акта.*Для клиента и сервиса/
				})
				.click();
			const preview = page.getByRole('dialog', { name: /^Акт приёма · №/ });
			await expect(preview.getByText(`Листов 1 · экземпляров ${count}`)).toBeVisible();
			await expect(sheet).toBeHidden();
			expect(posts).toHaveLength(1);
			await page.keyboard.press('Escape');
			await page.keyboard.press('n');
			await expect(arrow(page)).toBeVisible();
			await arrow(page).click();
			await page.keyboard.press('Escape');
			await expect(arrow(page)).toBeFocused();
			await expect(sheet).toBeVisible();
		});
	}

	test('Ctrl/⌘+Enter в меню закрывает его и возвращает к незаполненному полю', async ({ page }) => {
		await page.goto('/orders');
		await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
		await page.keyboard.press('n');
		await arrow(page).click();
		await menu(page).getByRole('menuitemcheckbox', { name: 'Наклейка' }).focus();
		await page.keyboard.press(`${await mod(page)}+Enter`);
		await expect(menu(page)).toBeHidden();
		const phone = sheetOf(page).getByRole('combobox', { name: 'Телефон', exact: true });
		await expect(phone).toHaveAttribute('aria-invalid', 'true');
		await expect(phone).toBeFocused();
	});

	test('пункт меню проверяет обязательные поля до создания заказа', async ({ page }) => {
		await page.goto('/orders');
		await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
		await page.keyboard.press('n');
		await arrow(page).click();
		await menu(page)
			.getByRole('menuitem', { name: /^2 акта/ })
			.click();
		const phone = sheetOf(page).getByRole('combobox', { name: 'Телефон', exact: true });
		await expect(phone).toHaveAttribute('aria-invalid', 'true');
		await expect(phone).toBeFocused();
	});

	test('«Ещё устройство» открывает акт принятого заказа и возвращает к следующему устройству', async ({
		page
	}) => {
		const sheet = await fillIntake(page);
		const next = sheet.getByRole('button', { name: 'Ещё устройство' });
		await expectBeside(sheet.getByRole('button', { name: 'Отмена' }), next);
		await expectBeside(next, sheet.getByRole('button', { name: /^Принять/ }));
		const saved = page.waitForResponse(
			(r) => r.request().method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders'
		);
		await next.click();
		const { id } = await (await saved).json();
		const act = previewOf(page, `Акт приёма · № ${id}`);
		await expectPage(act);
		await page.keyboard.press(`${await mod(page)}+Enter`);
		await page.keyboard.press('Escape');
		await expect(act).toBeHidden();
		const type = sheet.getByRole('combobox', { name: /^Тип устройства/ });
		await expect(type).toBeFocused();
		await expect(type).not.toHaveAttribute('aria-invalid', 'true');
		await expect(arrow(page)).toBeEnabled();
	});

	test('with «Акт приёма» on, the act opens in the preview after the order is saved', async ({
		page,
		request,
		browserName
	}) => {
		const id = await accept(page, true, browserName);
		await expectPage(previewOf(page, `Акт приёма · № ${id}`));
		expect((await fetchOrder(request, id)).malfunction).toBe('Не заряжается');
	});

	test('with «Наклейка» on too, its preview follows the act’s once that is closed', async ({
		page,
		browserName
	}) => {
		const id = await accept(page, true, browserName, true);
		const act = previewOf(page, `Акт приёма · № ${id}`);
		await expectPage(act);
		const sticker = previewOf(page, `Наклейка · № ${id}`);
		await expect(sticker).toHaveCount(0);
		await page.keyboard.press('Escape');
		await expect(act).toBeHidden();
		await expectPage(sticker);
		await page.keyboard.press('Escape');
		await expect(sticker).toBeHidden();
		await expect(page.getByRole('dialog')).toHaveCount(0);
	});

	test('Ctrl/⌘+Enter в меню сохраняет отметку наклейки и печатает обычный комплект', async ({
		page
	}) => {
		const sheet = await fillIntake(page);
		await arrow(page).click();
		const sticker = menu(page).getByRole('menuitemcheckbox', { name: 'Наклейка' });
		await sticker.click();
		await expect(sticker).toBeChecked();
		await sticker.focus();
		await page.keyboard.press(`${await mod(page)}+Enter`);
		await expect(sheet).toBeHidden();
		const act = page.getByRole('dialog', { name: /^Акт приёма · №/ });
		await expectPage(act);
		await page.keyboard.press('Escape');
		await expectPage(page.getByRole('dialog', { name: /^Наклейка · №/ }));
	});

	test('«Без печати» пропускает даже отмеченную наклейку только для текущего приёма', async ({
		page,
		browserName
	}) => {
		const id = await accept(page, false, browserName);
		await expect(page.getByRole('dialog')).toHaveCount(0);
		expect(await page.evaluate(() => localStorage.getItem('mw.print'))).toBeNull();
		const next = await fillIntake(page);
		await next.getByRole('button', { name: /^Принять/ }).click();
		const preview = page.getByRole('dialog', { name: /^Акт приёма · №/ });
		await expectPage(preview);
		await expect(previewOf(page, `Акт приёма · № ${id}`)).toHaveCount(0);
		await page.keyboard.press('Escape');
		await expect(page.getByRole('dialog')).toHaveCount(0);
	});

	test('основная кнопка использует сохранённый комплект рабочего места', async ({ page }) => {
		await page.goto('/settings/print');
		await page.getByRole('switch', { name: 'Акт приёма' }).click();
		await page.getByRole('switch', { name: 'Наклейка' }).click();
		const sheet = await fillIntake(page);
		await sheet.getByRole('button', { name: /^Принять/ }).click();
		await expectPage(page.getByRole('dialog', { name: /^Наклейка · №/ }));
		await expect(page.getByRole('dialog', { name: /^Акт приёма · №/ })).toHaveCount(0);
	});
});

test('«Выдать и напечатать» показывает сочетание при наведении и открывает акт после выдачи', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	const o = await createOrder(request, { model: m, status_id: ready, master: 'Тестов' });
	await patchOrder(request, o.id, { work_done: 'Замена разъёма', final_price: 150000 });
	const panel = await openPanel(page, m, o.id);
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${o.id}` });
	const withoutPrint = dialog.getByRole('button', { name: 'Выдать без печати', exact: true });
	const withPrint = dialog.getByRole('button', { name: 'Выдать и напечатать', exact: true });
	await dialog.getByRole('radio', { name: 'Наличные' }).check();
	await expect(withPrint).toBeEnabled();
	await expect(withoutPrint).toBeEnabled();
	await expect(dialog.getByRole('switch')).toHaveCount(0);
	await expect(dialog.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(/^1\s500$/);
	await expectBeside(dialog.getByRole('button', { name: 'Отмена' }), withoutPrint);
	await expectBeside(withoutPrint, withPrint);
	await expect(withPrint).toHaveText('Выдать и напечатать');
	await expect(withoutPrint).toHaveText('Выдать без печати');
	const shortcut = (await mod(page)) === 'Meta' ? '⌘+Enter' : 'Ctrl+Enter';
	const tip = page.getByRole('tooltip', { name: shortcut, exact: true });
	await withoutPrint.hover();
	await expect(tip).toBeHidden();
	await withPrint.hover();
	await expect(tip).toBeVisible();
	await withoutPrint.hover();
	await expect(tip).toBeHidden();
	const before = await page.evaluate(() => localStorage.getItem('mw.print'));
	await withPrint.click();
	await expect(dialog).toBeHidden();
	await expectPage(previewOf(page, `Акт выдачи · № ${o.id}`));
	expect((await fetchOrder(request, o.id)).issued_at).not.toBeNull();
	expect(await page.evaluate(() => localStorage.getItem('mw.print'))).toBe(before);
});

test('Ctrl/⌘+Enter открывает акт даже при прежнем запрете печати и фокусе на «Выдать без печати»', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	const o = await createOrder(request, { model: m, status_id: ready, master: 'Тестов' });
	await patchOrder(request, o.id, { work_done: 'Замена разъёма', final_price: 150000 });
	await page.addInitScript(() =>
		localStorage.setItem('mw.print', JSON.stringify({ v: 1, onIssue: { act: false } }))
	);
	const panel = await openPanel(page, m, o.id);
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${o.id}` });
	const withoutPrint = dialog.getByRole('button', { name: 'Выдать без печати', exact: true });
	await dialog.getByRole('radio', { name: 'Наличные' }).check();
	await expect(withoutPrint).toBeEnabled();
	await withoutPrint.focus();
	await expect(withoutPrint).toBeFocused();
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeHidden();
	await expectPage(previewOf(page, `Акт выдачи · № ${o.id}`));
	expect((await fetchOrder(request, o.id)).issued_at).not.toBeNull();
});

test('«Принять по гарантии» with its switch opens the warranty intake act', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M'), master: 'Тестов' });
	const filled = await patchOrder(request, o.id, {
		work_done: 'Замена разъёма',
		final_price: 150000
	});
	await issueOnCredit(request, filled);
	await page.goto(`/orders/${o.id}`);
	await expect(page.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	await page.getByRole('button', { name: 'Ещё действия' }).click();
	await page.getByRole('menuitem', { name: 'Принять по гарантии…' }).click();
	const dialog = page.getByRole('dialog', { name: `Приём заказа № ${o.id} по гарантии` });
	const printAct = dialog.getByRole('switch', { name: 'Печатать акт приёма по гарантии' });
	await expect(printAct).toBeChecked();
	await expectBeside(printAct, dialog.getByRole('button', { name: /^Принять/ }));
	await dialog.getByRole('textbox', { name: /^Жалоба/ }).fill('Снова не заряжается');
	// Ctrl/⌘+Enter from the switch too: it accepts, the switch is not toggled.
	await printAct.focus();
	const made = page.waitForResponse((r) => r.url().includes(`/orders/${o.id}/warranty-case?`));
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeHidden();
	const child = (await (await made).json()) as { id: number };
	expect(child.id).not.toBe(o.id);
	await expectPage(previewOf(page, `Акт приёма по гарантии · № ${child.id}`));
});

test('«Выдать и напечатать» после гарантийного приёма открывает акт выдачи после гарантии', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m, master: 'Тестов' });
	const filled = await patchOrder(request, o.id, {
		work_done: 'Замена разъёма',
		final_price: 150000
	});
	const issued = await issueOnCredit(request, filled);
	const child = await warrantyIntake(request, issued.id, 'Снова не заряжается');
	await setStatus(request, child.id, await statusId(request, 'Диагностика'));
	const ready = await patchOrder(request, child.id, {
		work_done: 'Исправили контакт',
		master_user_id: o.master_user_id
	});
	await expect(
		await request.post(`/api/v1/orders/${child.id}/warranty-decision?version=${ready.version}`, {
			data: { state: 'covered', conclusion: 'Плохой контакт' }
		})
	).toBeOK();
	const panel = await openPanel(page, m, child.id);
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${child.id}` });
	await expect(dialog.getByRole('textbox', { name: 'Базовая цена' })).toBeDisabled();
	await dialog.getByRole('button', { name: 'Выдать и напечатать', exact: true }).click();
	await expect(dialog).toBeHidden();
	await expectPage(previewOf(page, `Акт выдачи после гарантии · № ${child.id}`));
});

test('Ctrl F «Пустой акт приёма» opens the blank act', async ({ page }) => {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press(`${await mod(page)}+KeyF`);
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await expect(palette).toBeVisible();
	await palette.getByRole('combobox').fill('пустой акт');
	await palette.getByRole('option', { name: /Пустой акт приёма/ }).click();
	await expectPage(previewOf(page, 'Пустой акт приёма'));
});

test('«Образец» waits for the terms just typed: the sample is asked for once they are saved', async ({
	page
}) => {
	const events: string[] = [];
	// A slow save: a sample asked for before its answer would be drawn with the old terms. The terms of the
	// shared server stay as they are: the save is answered here, on purpose, with what was sent on top.
	await page.route('**/api/v1/settings', async (route) => {
		if (route.request().method() !== 'PATCH') return route.continue();
		const sent = route.request().postDataJSON() as object;
		await new Promise((r) => setTimeout(r, 500));
		const response = await page.request.get('/api/v1/settings');
		await route.fulfill({ response, json: { ...(await response.json()), ...sent } });
	});
	page.on('requestfinished', (r) => {
		if (r.method() === 'PATCH' && new URL(r.url()).pathname === '/api/v1/settings')
			events.push('saved');
	});
	page.on('request', (r) => {
		if (new URL(r.url()).pathname === '/api/v1/documents/intake_act') events.push('sample');
	});
	await page.goto('/settings/documents');
	await page.getByRole('button', { name: 'Условия приёма', exact: true }).click();
	const field = page.getByRole('textbox', { name: 'Условия приёма' });
	await expect(field).toBeEnabled();
	await field.fill(uniq('Условия'));
	// Right away, before the pause of the autosave is over.
	await page
		.getByRole('list', { name: 'Акты' })
		.getByRole('button', { name: 'Образец: Акт приёма', exact: true })
		.click();
	await expectPage(previewOf(page, 'Образец · Акт приёма'));
	expect(events).toContain('saved');
	expect(events.indexOf('saved')).toBeLessThan(events.indexOf('sample'));
});

test('settings: «Образец» of every document and «Пробная наклейка» open their preview', async ({
	page
}) => {
	await page.goto('/settings/documents');
	const list = page.getByRole('list', { name: 'Акты' });
	await expect(list.getByRole('listitem')).toHaveText([
		/^Акт приёма/,
		/^Акт выдачи/,
		/^Акт приёма по гарантии/,
		/^Акт выдачи после гарантии/,
		/^Пустой акт приёма/
	]);
	const labels = page.getByRole('list', { name: 'Наклейки и калибровка' });
	await expect(labels.getByRole('listitem')).toHaveText([
		/^Наклейка/,
		/^Наклейка ячейки/,
		/^Пробная наклейка/
	]);
	await labels.getByRole('button', { name: 'Образец: Наклейка', exact: true }).click();
	const sample = previewOf(page, 'Образец · Наклейка');
	await expectPage(sample);
	await page.keyboard.press('Escape');
	await expect(sample).toBeHidden();

	await page.goto('/settings/print');
	await page.getByRole('button', { name: 'Пробная наклейка' }).click();
	await expectPage(previewOf(page, 'Пробная наклейка'));
});

test('скидка клиента и срочность учитываются при выдаче без печати, следующий заказ печатается с клавиатуры', async ({
	page,
	request
}) => {
	const c = await createClient(request, { full_name: uniq('Клиент') });
	await page.goto('/clients?client=' + c.id);
	const client = page.getByRole('dialog', { name: c.full_name });
	await client.getByRole('button', { name: 'Персональная скидка в процентах' }).click();
	await client.getByRole('textbox', { name: 'Персональная скидка' }).fill('10');
	await expect
		.poll(async () => (await fetchClient(request, c.id)).discount_rule)
		.toEqual({ percent_bps: 1000 });
	const make = () =>
		createOrder(request, { model: uniq('Срок'), client: { existing: c.id }, master: 'Тестов' });
	const o = await make();
	await patchOrder(request, o.id, { work_done: 'Чистка', final_price: 100000 });
	const panel = await openPanel(page, o.model, o.id);
	await expect(panel.getByRole('textbox', { name: 'Скидка' })).toHaveValue('10');
	await panel.getByRole('button', { name: 'За срочность в процентах' }).click();
	await panel.getByRole('textbox', { name: 'За срочность' }).fill('20');
	await expect.poll(async () => (await fetchOrder(request, o.id)).urgency_fee).toBe(20000);
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const dialog = page.getByRole('dialog', { name: 'Выдача заказа № ' + o.id });
	await expect(dialog.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(/1\s100/);
	await dialog.getByRole('radio', { name: 'Наличные' }).check();
	const before = await page.evaluate(() => localStorage.getItem('mw.print'));
	await dialog.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(async () => (await fetchOrder(request, o.id)).issued_at).not.toBeNull();
	await expect(previewOf(page, 'Акт выдачи · № ' + o.id)).toHaveCount(0);
	expect(await fetchPayments(request, o.id)).toMatchObject({
		prepayment: 0,
		paid: 110000,
		payments: [{ stage: 'at_issue', amount: 110000 }]
	});
	expect(await page.evaluate(() => localStorage.getItem('mw.print'))).toBe(before);
	const next = await make();
	await patchOrder(request, next.id, { work_done: 'Чистка', final_price: 100000 });
	const nextPanel = await openPanel(page, next.model, next.id);
	await nextPanel.getByRole('button', { name: /^Выдать/ }).click();
	const again = page.getByRole('dialog', { name: 'Выдача заказа № ' + next.id });
	await expect(again.getByRole('radio', { checked: true })).toHaveCount(0);
	await again.getByRole('radio', { name: 'Карта' }).check();
	await expect(
		again.getByRole('button', { name: 'Выдать и напечатать', exact: true })
	).toBeEnabled();
	await again
		.getByRole('textbox', { name: /^Выполненные работы/ })
		.press(`${await mod(page)}+Enter`);
	await expect(again).toBeHidden();
	await expectPage(previewOf(page, `Акт выдачи · № ${next.id}`));
});

test('печать в долг ждёт подтверждения обновлённого остатка после платежа коллеги', async ({
	page,
	request
}) => {
	const ready = await statusId(request, 'Готов');
	const { id, model } = await createOrder(request, {
		model: uniq('Ремонт'),
		status_id: ready,
		master: 'Тестов'
	});
	await patchOrder(request, id, { work_done: 'Чистка', final_price: 300_000 });
	const panel = await openPanel(page, model, id);
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
	await issue.getByRole('button', { name: 'Без оплаты' }).click();
	const print = issue.getByRole('button', { name: 'Выдать и напечатать' });
	const preview = previewOf(page, `Акт выдачи · № ${id}`);
	const question = page.getByRole('alertdialog', { name: 'Выдать заказ в долг?' });
	const confirm = question.getByRole('button', { name: 'Выдать в долг' });
	await print.click();
	await expect(question).toContainText('Долг клиента 3 000 ₽');
	const info = await (await request.get('/api/v1/server-info')).json();
	await expect(
		await request.post(`/api/v1/orders/${id}/payments`, {
			data: {
				day: info.server_time.slice(0, 10),
				amount: 100_000,
				received_by: 'Тестов',
				request_key: uniq('pay')
			}
		})
	).toBeOK();
	await confirm.click();
	await expect(issue).toContainText('Долг клиента 2 000 ₽');
	await expect(issue.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue('0');
	await expect(preview).toHaveCount(0);
	expect((await fetchOrder(request, id)).issued_at).toBeNull();
	await print.click();
	await expect(question).toContainText('Долг клиента 2 000 ₽');
	await confirm.click();
	await expect(issue).toBeHidden();
	await expectPage(preview);
	expect((await fetchOrder(request, id)).settlement?.kind).toBe('collectible');
	expect((await fetchPayments(request, id)).payments).toHaveLength(1);
});
