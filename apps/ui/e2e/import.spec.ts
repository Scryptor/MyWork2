import fs from 'node:fs/promises';
import path from 'node:path';
import { expect, test as base, type Page } from '@playwright/test';
import type { FolderCheck } from '$api/FolderCheck';
import type { ServerInfo } from '$api/ServerInfo';
import { sessionToken, tinyPng, uniq } from './support/api';
import { freshOrigin } from './support/fresh';
import {
	emptyFolder,
	legacyFolder,
	MW2_ADMIN_LOGIN,
	MW2_ADMIN_PASSWORD,
	type LegacyFolder
} from './support/legacy';
import { orderPanel, submitLogin } from './support/ui';

// The transfer from MyWork 2 (spec 6.9) on a new base of its own (`--fresh`, one per engine). The folder is
// synthetic (`make_fixture`); its base has users, so once the transfer is written the program asks to sign in.
// The tests go in this order: a wrong folder on the new base, the transfer, then «Настройки» on its result.
const test = base.extend({
	baseURL: async ({ browserName }, use) => use(freshOrigin('import', browserName))
});
test.describe.configure({ mode: 'serial' });

let folder: LegacyFolder;
test.beforeAll(async () => {
	folder = await legacyFolder();
});
test.afterAll(async () => {
	await folder?.remove();
});

const STAGES = ['Чтение базы', 'Разбор', 'Копирование файлов', 'Запись', 'Установка файлов'];
const SIGN_IN =
	'Перенос записан. Чтобы увидеть отчёт, войдите с логином и паролем из MyWork 2: логин — имя пользователя, которое выбиралось из списка в MyWork 2';

const pathField = (page: Page) => page.getByRole('textbox', { name: 'Путь к папке MyWork 2' });

function signInAfterImport(page: Page) {
	return submitLogin(page, { login: MW2_ADMIN_LOGIN, password: MW2_ADMIN_PASSWORD });
}

/** The progress went through to the written base; «Войти» leads to the sign-in and then to the report. */
async function signInForReport(page: Page): Promise<number> {
	const steps = page.getByRole('list', { name: 'Ход переноса' });
	await expect(steps.getByRole('listitem')).toHaveText(STAGES.map((s) => new RegExp(s)));
	await expect(page.getByText(SIGN_IN)).toBeVisible();
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/login\?next=%2Fsettings%2Fimport%2Flatest$/);
	await signInAfterImport(page);
	await expect(page).toHaveURL(/\/settings\/import\/\d+$/);
	return Number(new URL(page.url()).pathname.split('/').at(-1));
}

test('a wrong folder: «Проверить» says what is wrong, and nothing is transferred', async ({
	page,
	request
}) => {
	const empty = await emptyFolder();
	try {
		await page.goto('/');
		await expect(page).toHaveURL(/\/setup$/);
		await page.getByRole('button', { name: /Перенести из MyWork 2/ }).click();
		const check = page.getByRole('button', { name: 'Проверить' });

		await pathField(page).fill(path.join(empty.path, 'нет такой'));
		await check.click();
		await expect(page.getByRole('alert')).toContainText('Папка не найдена');
		await expect(page.getByRole('button', { name: 'Перенести' })).toHaveCount(0);

		await pathField(page).fill(empty.path);
		await check.click();
		await expect(page.getByRole('alert')).toContainText('В папке нет baza.sqlite');
		await expect(page.getByRole('button', { name: 'Перенести' })).toHaveCount(0);

		// A changed path forgets the old answer.
		await pathField(page).fill(folder.path);
		await expect(page.getByRole('alert')).toHaveCount(0);

		const info = (await (await request.get('/api/v1/server-info')).json()) as ServerInfo;
		expect(info.setup_required).toBe(true);
	} finally {
		await empty.remove();
	}
});

test('transfer: what was found, the progress, sign-in as a user of MyWork 2, the report and an order of a group', async ({
	page,
	request
}) => {
	// What the server finds there: the screen must show the same.
	const found = (await (
		await request.post('/api/v1/legacy-import/check', { data: { path: folder.path } })
	).json()) as FolderCheck;
	expect(found.ok).toBe(true);

	await page.goto('/');
	await expect(page).toHaveURL(/\/setup$/);
	await page.getByRole('button', { name: /Перенести из MyWork 2/ }).click();
	await pathField(page).fill(folder.path);
	await page.getByRole('button', { name: 'Проверить' }).click();
	const result = page.getByRole('region', { name: 'Что нашлось' });
	await expect(result.getByRole('definition')).toHaveText([
		found.schema_version!,
		String(found.orders),
		String(found.clients),
		new RegExp(`^${found.files} \\(.+\\)$`)
	]);
	await expect(result.getByRole('radiogroup')).toHaveAccessibleName(
		/Предоплаты из MyWork 2.*500\sруб\./
	);
	await expect(result.getByRole('button', { name: 'Перенести' })).toBeDisabled();
	await result.getByRole('radio', { name: 'Начать кассу без предоплат' }).check();

	await page.getByRole('button', { name: 'Перенести' }).click();
	const id = await signInForReport(page);

	// The report: the totals, the groups that need attention, the orders of a group.
	await expect(page.getByRole('heading', { name: 'Отчёт о переносе' })).toBeVisible();
	const totals = page.getByRole('list', { name: 'Итоги' });
	await expect(totals.getByRole('listitem').filter({ hasText: 'Заказов' })).toContainText(
		String(found.orders)
	);
	// The stock of the synthetic folder: four items.
	await expect(totals.getByRole('listitem').filter({ hasText: 'Позиций склада' })).toContainText(
		'4'
	);
	await expect(page.getByRole('heading', { name: 'Требует внимания' })).toBeVisible();
	const dates = page.getByRole('button', { name: /^Не разобрана дата/ });
	await expect(dates).toHaveAttribute('aria-expanded', 'false');
	await dates.click();
	await expect(dates).toHaveAttribute('aria-expanded', 'true');
	const first = page
		.getByRole('list', { name: 'Заказы: Не разобрана дата' })
		.getByRole('button')
		.first();
	const number = Number((await first.textContent())!.replace(/\D/g, ''));
	expect(number).toBeGreaterThan(0);
	// Dates of the history are not of an order: their entries are under the numbers.
	const dateEntries = page.getByRole('list', { name: 'Записи: Не разобрана дата' });
	await expect(dateEntries.getByRole('listitem')).toHaveText([
		/^История статусов · 7/,
		/^История · 4/
	]);
	await first.click();
	const panel = orderPanel(page, number);
	await expect(panel).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();

	// A group without orders opens into its entries too; «Что это?» of a group explains its code.
	const next = page.getByRole('button', { name: /^Следующий номер заказа/ });
	await expect(next).toHaveAttribute('aria-expanded', 'false');
	await next.click();
	await expect(next).toHaveAttribute('aria-expanded', 'true');
	const entries = page.getByRole('list', { name: 'Записи: Следующий номер заказа' });
	await expect(entries.getByRole('listitem')).toHaveCount(1);
	await expect(entries.getByRole('listitem').first()).toHaveText(/^Заказ/);
	await expect(entries).not.toContainText('Catalog');
	await expect(entries).toContainText('Следующий заказ получит этот номер.');
	await page.getByRole('button', { name: 'Что такое «Не разобрана дата»' }).click();
	const help = page.getByRole('dialog', { name: 'Не разобрана дата' });
	await expect(help).toContainText('Перенос даты не угадывал');
	await help.getByRole('button', { name: 'Понятно' }).click();
	await expect(help).toBeHidden();

	// «Сохранить отчёт»: the text of the report as a file.
	const saving = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Сохранить отчёт' }).click();
	const download = await saving;
	expect(download.suggestedFilename()).toMatch(/^mywork2-import-\d{4}-\d{2}-\d{2}-\d{4}\.txt$/);
	const text = await fs.readFile((await download.path())!, 'utf8');
	expect(text).toContain('Не разобрана дата');

	await page.getByRole('link', { name: 'К заказам' }).click();
	await expect(page).toHaveURL(/\/orders$/);
	await expect(page.getByRole('heading', { name: 'Первый запуск' })).toHaveCount(0);
	expect(id).toBeGreaterThan(0);

	// После переноса «Отметки» видны сразу и отражают оба флага прежней базы.
	const grid = page.getByRole('grid', { name: 'Заказы' });
	await expect(grid.getByRole('columnheader', { name: 'Отметки' })).toBeVisible();
	await page.goto('/orders?chips=all');
	for (const [number, label] of [
		['2', 'Заказать запчасть'],
		['3', 'Позвонить']
	] as const) {
		const row = grid
			.getByRole('row')
			.filter({ has: page.getByRole('gridcell', { name: number, exact: true }) });
		await expect(row.getByRole('gridcell', { name: label })).toBeVisible();
	}

	// У двух выданных заказов в MyWork 2 есть цена, но окончательный расчёт не записывался.
	await page.goto('/reports');
	await page.getByRole('tab', { name: 'Долги' }).click();
	await expect(page.getByText('Задолженности по выданным заказам нет')).toBeVisible();

	// Полный администратор из MyWork 2 сразу видит кассу и стандартные статьи.
	await page.goto('/cash?period=all&p=all');
	await expect(page.getByText(/У старых платежей точка определена по заказу/)).toBeVisible();
	const journal = page.getByRole('table', { name: 'Операции кассы' });
	await expect(journal.getByText('Точка по заказу').first()).toBeVisible();
	await expect(journal.getByText('Сверка предоплат MyWork 2', { exact: true })).toBeVisible();
	await expect(page.getByRole('button', { name: /^Не указан\s*0\sруб\./ })).toBeVisible();
	await expect(journal.getByRole('button', { name: 'Вернуть деньги' })).toHaveCount(0);
	await page.getByRole('button', { name: 'Расход', exact: true }).click();
	await page.getByRole('combobox', { name: /Статья/ }).click();
	await expect(page.getByRole('option', { name: 'Закупка запчастей' })).toBeVisible();
});

test('сверка старого заказа, две кассы, погашение и отмена доплаты', async ({
	page,
	browser,
	baseURL
}) => {
	async function openCard(tab: Page) {
		await tab.goto('/orders/1');
		await expect(tab).toHaveURL(/\/login/);
		await signInAfterImport(tab);
		const money = tab.getByRole('region', { name: 'Деньги', exact: true });
		await expect(money).toBeVisible();
		return money;
	}
	const money = await openCard(page);
	await expect(money).toContainText('Окончательный расчёт неизвестен');
	await money.getByRole('button', { name: 'Учесть в долгах…' }).click();
	const decision = page.getByRole('dialog', { name: 'Сверка по заказу № 1' });
	await decision.getByRole('textbox', { name: /Долг на сегодня/ }).fill('800');
	await decision.getByRole('textbox', { name: /Основание/ }).fill(uniq('Акт'));
	await decision.getByRole('button', { name: /Подтвердить/ }).click();
	await expect(money).toContainText('Долг 800 руб.');
	const entries = money.getByRole('list', { name: 'Платежи' }).getByRole('listitem');
	await expect(entries).toHaveCount(0);
	await page.reload();
	await expect(money).toContainText('Долг 800 руб.');

	const other = await browser.newPage({ baseURL });
	const payment = page.getByRole('dialog', { name: 'Оплата по заказу № 1' });
	const amount = payment.getByRole('textbox', { name: /^Сумма/ });
	const submit = payment.getByRole('button', { name: /^Принять/ });
	try {
		const second = await openCard(other);
		await second.getByRole('button', { name: 'Принять оплату…' }).click();
		const stale = other.getByRole('dialog', { name: 'Оплата по заказу № 1' });
		await expect(stale.getByRole('textbox', { name: /^Сумма/ })).toHaveValue('800');
		await money.getByRole('button', { name: 'Принять оплату…' }).click();
		await expect(amount).toHaveValue('800');
		await amount.fill('300');
		await submit.click();
		await expect(money).toContainText('Долг 500 руб.');
		await stale.getByRole('button', { name: /^Принять/ }).click();
		await expect(stale).toBeHidden();
		await expect(second).toContainText('Долг 500 руб.');
		await expect(second.getByRole('listitem')).toHaveCount(1);
	} finally {
		await other.close();
	}

	await money.getByRole('button', { name: 'Принять оплату…' }).click();
	await expect(amount).toHaveValue('500');
	await submit.click();
	await expect(money).toContainText('К оплате 0 руб.');
	await expect(entries).toHaveCount(2);
	await page.goto('/reports?tab=debts');
	await expect(page.getByText('Задолженности по выданным заказам нет')).toBeVisible();
	await page.goto('/orders/1');
	await entries
		.filter({ hasText: /500\sруб\./ })
		.getByRole('button', { name: 'Удалить платёж' })
		.click();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Удалить', exact: true }).click();
	await expect(money).toContainText('Долг 500 руб.');
	await page.goto('/reports?tab=debts');
	await expect(
		page.getByRole('table', { name: 'Задолженность клиентов' }).getByRole('row', { name: /Итого/ })
	).toContainText('500 руб.');
});

test('a long imported stock note can be corrected in steps without losing the source', async ({
	page
}) => {
	await page.goto('/stock?item=4');
	await expect(page).toHaveURL(/\/login/);
	await signInAfterImport(page);
	const panel = page.getByRole('dialog', { name: 'ТЕЛЕФОН ДИСПЛЕЙ' });
	const note = panel.getByRole('textbox', { name: 'Примечание' });
	const original = 'А'.repeat(2010);
	await expect(note).toHaveValue(original);
	const intermediate = 'Б'.repeat(2005);
	await note.fill(intermediate);
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await page.reload();
	await expect(note).toHaveValue(intermediate);
	await note.fill(uniq('Исправлено'));
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await page.reload();
	await expect(note).toHaveValue(/^Исправлено/);
	await panel.getByText('Исходное примечание из MyWork 2').click();
	await expect(panel.getByText(original, { exact: true })).toBeVisible();
});

test('«Настройки → Импорт из MyWork 2»: the past import with its report; «Перенести снова» replaces the data', async ({
	page
}) => {
	await page.goto('/settings/import');
	await expect(page).toHaveURL(/\/login\?next=%2Fsettings%2Fimport$/);
	await signInAfterImport(page);
	await expect(page.getByRole('heading', { name: 'Импорт из MyWork 2' })).toBeVisible();
	const past = page.getByRole('list', { name: 'Прошлые импорты' }).getByRole('listitem');
	await expect(past).toHaveCount(1);
	await expect(past.first()).toContainText(folder.path);
	await expect(past.first()).toContainText('Заказов: 11');
	await past.first().getByRole('link').click();
	await expect(page).toHaveURL(/\/settings\/import\/\d+$/);
	await expect(page.getByRole('heading', { name: 'Отчёт о переносе' })).toBeVisible();

	await page.goto('/settings/import');
	await page.getByRole('button', { name: 'Перенести снова' }).click();
	await pathField(page).fill(folder.path);
	await page.getByRole('button', { name: 'Проверить' }).click();
	await expect(page.getByRole('region', { name: 'Что нашлось' })).toBeVisible();
	await page.getByRole('radio', { name: 'Учесть предоплаты в кассе' }).check();
	await page.getByRole('button', { name: 'Перенести' }).click();
	const confirm = page.getByRole('alertdialog', { name: 'Заменить данные?' });
	await expect(confirm).toContainText('Пользователи и пароли станут такими, как в MyWork 2');
	// The folder of the copy is the server's own: `<data folder>/backups`.
	await expect(confirm).toContainText(/Нынешние данные сохранятся копией в папке \S+backups\./);
	await confirm.getByRole('button', { name: 'Заменить' }).click();

	// The replacement closed every session, this one too.
	await signInForReport(page);
	await expect(page.getByRole('heading', { name: 'Отчёт о переносе' })).toBeVisible();
	await expect(page.getByRole('main')).toContainText('с заменой');
	// The replaced base keeps no record of the imports before it.
	await page.goto('/settings/import');
	const now = page.getByRole('list', { name: 'Прошлые импорты' }).getByRole('listitem');
	await expect(now).toHaveCount(1);
	await expect(now.first()).toContainText('с заменой');
});

test.describe('Первый запуск после создания администратора', () => {
	test.use({
		baseURL: async ({ browserName }, use) => use(freshOrigin('importWithAdmin', browserName))
	});

	test('перенос требует замены, после входа из MyWork 2 открываются заказы и фото', async ({
		page,
		request
	}) => {
		const info = async () =>
			(await (await request.get('/api/v1/server-info')).json()) as ServerInfo;
		expect(await info()).toMatchObject({ auth_required: true, setup_required: true });

		// В фикстуре у заказа № 3 только видео. Добавляем настоящее изображение с известными байтами.
		const name = `${uniq('photo')}.png`;
		const original = path.join(folder.path, 'ClientFiles', '2', '3', name);
		const bytes = tinyPng(17);
		await fs.writeFile(original, bytes);
		// До обновления клиент не мог принять решение о предоплатах. Переносим прежним запросом.
		await page.route('**/api/v1/server-info', async (route) => {
			const response = await route.fetch();
			const legacy = await response.json();
			delete legacy.legacy_cash_review;
			await route.fulfill({ response, json: legacy });
		});
		await page.goto('/orders');
		await expect(page).toHaveURL(/\/login\?next=%2Fsetup$/);
		await submitLogin(page);
		await expect(page).toHaveURL(/\/setup$/);
		const oldSession = await sessionToken(page);
		expect(oldSession).toBeTruthy();

		await page.getByRole('button', { name: /Перенести из MyWork 2/ }).click();
		await pathField(page).fill(folder.path);
		await page.getByRole('button', { name: 'Проверить' }).click();
		await expect(page.getByText('В базе уже есть данные')).toBeVisible();
		await expect(page.getByRole('button', { name: 'Перенести', exact: true })).toHaveCount(0);
		await page.getByRole('button', { name: 'Перенести с заменой' }).click();
		await page
			.getByRole('region', { name: 'Что нашлось' })
			.getByRole('button', { name: 'Перенести' })
			.click();
		const confirm = page.getByRole('alertdialog', { name: 'Заменить данные?' });
		await expect(confirm).toContainText('Нынешние данные сохранятся копией');
		await confirm.getByRole('button', { name: 'Заменить' }).click();
		await signInForReport(page);
		await expect(page.getByRole('main')).toContainText('с заменой');
		expect(await info()).toMatchObject({ auth_required: true, setup_required: false });
		const expired = await request.get('/api/v1/orders/3', {
			headers: { Authorization: `Bearer ${oldSession}` }
		});
		expect(expired.status()).toBe(401);

		// Сервер должен отдавать свою копию после удаления исходного фото.
		await fs.unlink(original);
		await page.getByRole('link', { name: 'К заказам' }).click();
		await expect(page).toHaveURL(/\/orders$/);
		await page.goto('/orders?chips=all');
		const grid = page.getByRole('grid', { name: 'Заказы' });
		await expect(grid.getByRole('gridcell', { name: '3', exact: true })).toBeVisible();
		await page.goto('/orders/3');
		await expect(page.getByRole('heading', { name: '№ 3', level: 1 })).toBeVisible();
		const image = page.waitForResponse(/\/api\/v1\/attachments\/\d+\/file$/);
		await page.getByRole('button', { name: `Открыть фото: ${name}` }).click();
		const viewer = page.getByRole('dialog', { name: 'Просмотр фото' });
		await expect(viewer.getByRole('img', { name })).toHaveJSProperty('naturalWidth', 2);
		expect(await (await image).body()).toEqual(bytes);
	});

	test('после обновления из уведомления можно сверить кассу и сохранить предоплату заказа', async ({
		page,
		request
	}) => {
		await page.goto('/orders');
		await expect(page).toHaveURL(/\/login/);
		await signInAfterImport(page);
		await page.getByRole('button', { name: 'Открыть кассу' }).click();
		await expect(page).toHaveURL(/\/cash\?p=all$/);
		const review = page.getByRole('button', { name: 'Проверить остаток' });
		await review.click();
		const dialog = page.getByRole('dialog', { name: 'Сверка предоплат MyWork 2' });
		await expect(dialog.getByText('Заказ № 2', { exact: true })).toBeVisible();
		await dialog.getByRole('button', { name: 'Исключить из кассы' }).click();
		await page.getByRole('button', { name: 'Подтвердить вычет' }).click();
		await expect(page.getByRole('button', { name: /^Не указан\s*0\sруб\./ })).toBeVisible();
		await page.reload();
		await expect(page.getByText('Сверка предоплат MyWork 2', { exact: true })).toBeVisible();
		await expect(review).toHaveCount(0);
		const order = await request.get('/api/v1/orders/2', {
			headers: { Authorization: `Bearer ${await sessionToken(page)}` }
		});
		expect(await order.json()).toMatchObject({ prepayment: 50000, paid: 50000 });
	});
});
