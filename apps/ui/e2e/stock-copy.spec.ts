import { expect, test, type Page } from '@playwright/test';
import type { StockItem } from '$api/StockItem';
import type { StockPage } from '$api/StockPage';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD, sessionToken, uniq } from './support/api';

const origin = 'http://127.0.0.1:4174';
test.use({ baseURL: origin, viewport: { width: 1366, height: 768 } });

async function signIn(page: Page, login: string, password: string) {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(login);
	await page.getByLabel('Пароль').fill(password);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
}

async function fixture(page: Page) {
	await signIn(page, E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD);
	const headers = { Authorization: 'Bearer ' + (await sessionToken(page)) };
	const model = uniq('M');
	const compatibility = [{ brand: 'Кит', model: 'М2' }];
	const added = await page.request.post('/api/v1/stock', {
		headers,
		data: {
			part_type: 'Дисплей',
			brand: 'Кит',
			model,
			color: 'Чёрный',
			note: 'С рамкой',
			compatibility,
			quantity: 7,
			restock_threshold: 2,
			price: 220000
		}
	});
	await expect(added).toBeOK();
	const item: StockItem = await added.json();
	const url = '/stock?q=' + encodeURIComponent(model) + '&item=' + item.id;
	return { headers, item, model, compatibility, url };
}

test('Сотрудник без права удаления создаёт два варианта и отменяет третий, исходная карточка остаётся открытой', async ({
	page,
	browser
}) => {
	const { headers, item, model, compatibility, url } = await fixture(page);
	const role = await page.request.post('/api/v1/roles', {
		headers,
		data: { name: uniq('Приёмка'), permissions: ['stock_view', 'stock_create'] }
	});
	await expect(role).toBeOK();
	const login = uniq('copy');
	const password = 'e2e-copy-password';
	const user = await page.request.post('/api/v1/users', {
		headers,
		data: {
			login,
			password,
			display_name: login,
			role_id: (await role.json()).id,
			can_sign_in: true,
			is_master: false
		}
	});
	await expect(user).toBeOK();
	const employee = await browser.newPage({
		baseURL: origin,
		viewport: { width: 1366, height: 768 }
	});
	try {
		await signIn(employee, login, password);
		await employee.goto(url);
		const panel = employee.getByRole('dialog', { name: item.display_name });
		await expect(panel.getByRole('textbox', { name: 'Наименование' })).toBeDisabled();
		await panel.getByRole('button', { name: 'Ещё действия' }).click();
		await expect(employee.getByRole('menuitem', { name: 'Удалить позицию' })).toHaveCount(0);
		await employee.getByRole('menuitem', { name: 'Создать копию' }).click();
		const copy = employee.getByRole('dialog', { name: /Копия позиции/ });
		await expect(copy).toContainText(new RegExp('арт\\. ' + item.id, 'i'));
		const series = employee.getByRole('dialog', { name: 'Новая позиция' });
		const saved: number[] = [];
		for (const color of ['Белый', 'Синий']) {
			const form = saved.length ? series : copy;
			await expect(form.getByRole('textbox', { name: 'Количество' })).toHaveValue('0');
			await expect(form.getByRole('combobox', { name: 'Цвет' })).toHaveValue(
				saved.length ? 'Белый' : 'Чёрный'
			);
			const name = form.getByRole('combobox', { name: 'Наименование' });
			await expect(name).toHaveValue('');
			await form.getByRole('combobox', { name: 'Цвет' }).fill(color);
			await expect(name).toHaveAttribute('placeholder', 'Дисплей Кит ' + model + ' ' + color);
			if (saved.length) {
				await form.getByRole('button', { name: 'Убрать Кит М2' }).click();
				await form.getByRole('button', { name: 'Обнулить порог' }).click();
			}
			const answer = employee.waitForResponse(
				(response) =>
					response.url().endsWith('/api/v1/stock/entries') && response.request().method() === 'POST'
			);
			await form.getByRole('button', { name: 'Сохранить и создать ещё' }).click();
			const result = await answer;
			expect(result.ok()).toBe(true);
			const created: number = (await result.json()).id;
			saved.push(created);
			await expect(series.getByText('Добавлена позиция · арт. ' + created)).toBeVisible();
			await expect(series.getByRole('textbox', { name: 'Количество' })).toHaveValue('0');
			await expect(series.getByRole('combobox', { name: 'Наименование' })).toBeFocused();
			expect(new URL(employee.url()).searchParams.get('item')).toBe(String(item.id));
		}
		await series.getByRole('button', { name: 'Отмена' }).click();
		await expect(series).toBeHidden();
		await expect(panel).toBeVisible();
		const list = await page.request.get('/api/v1/stock', { headers, params: { query: model } });
		await expect(list).toBeOK();
		const { items, total }: StockPage = await list.json();
		expect(total).toBe(3);
		expect(new Set([item.id, ...saved]).size).toBe(3);
		expect(items.find((v) => v.id === item.id)).toMatchObject({
			color: 'Чёрный',
			quantity: 7,
			compatibility,
			version: item.version
		});
		expect(items.find((v) => v.id === saved[0])).toMatchObject({
			color: 'Белый',
			quantity: 0,
			compatibility,
			restock_threshold: 2,
			price: 220000
		});
		expect(items.find((v) => v.id === saved[1])).toMatchObject({
			color: 'Синий',
			quantity: 0,
			compatibility: [],
			restock_threshold: 0,
			price: 220000
		});
	} finally {
		await employee.close();
	}
});

test('Копия открывается только после разрешения конфликта и сохранения образца', async ({
	page
}) => {
	const { headers, item, url } = await fixture(page);
	await page.goto(url);
	const panel = page.getByRole('dialog', { name: item.display_name });
	const note = panel.getByRole('textbox', { name: 'Примечание' });
	await expect(note).toHaveValue('С рамкой');
	// Уведомление о правке коллеги обновляет чистую карточку. Даём ему прийти,
	// когда редактор уже отправил свою правку по той же исходной версии.
	const revision = '/api/v1/stock/' + item.id + '?version=' + item.version;
	let release!: () => void;
	const gate = new Promise<void>((resolve) => (release = resolve));
	await page.route(
		(url) => url.pathname + url.search === revision,
		async (route) => {
			await gate;
			await route.continue();
		},
		{ times: 1 }
	);
	const sending = page.waitForRequest((r) => r.method() === 'PATCH' && r.url().endsWith(revision));
	const conflict = page.waitForResponse(
		(r) => r.request().method() === 'PATCH' && r.url().endsWith(revision)
	);
	async function copy() {
		await panel.getByRole('button', { name: 'Ещё действия' }).click();
		await page.getByRole('menuitem', { name: 'Создать копию' }).click();
	}
	const form = page.getByRole('dialog', { name: /Копия позиции/ });
	try {
		await note.fill('Моя правка');
		await copy();
		await sending;
		await expect(form).toHaveCount(0);
		const edited = await page.request.patch(revision, {
			headers,
			data: { note: 'Правка коллеги' }
		});
		await expect(edited).toBeOK();
	} finally {
		release();
	}
	expect((await conflict).status()).toBe(409);
	const resolve = panel.getByRole('button', { name: 'Взять новое' });
	await expect(resolve).toBeVisible();
	await expect(form).toHaveCount(0);
	await resolve.click();
	await expect(note).toHaveValue('Правка коллеги');
	await note.fill('Итоговая правка');
	await copy();
	await expect(form.getByRole('textbox', { name: 'Примечание' })).toHaveValue('Итоговая правка');
	await form.getByRole('combobox', { name: 'Наименование' }).fill(uniq('Новый экран'));
	await form.getByRole('button', { name: 'Добавить', exact: true }).click();
	await expect(form).toBeHidden();
	await expect(page.getByRole('dialog', { name: /Новый экран/ })).toBeVisible();
	expect(new URL(page.url()).searchParams.get('item')).not.toBe(String(item.id));
});
