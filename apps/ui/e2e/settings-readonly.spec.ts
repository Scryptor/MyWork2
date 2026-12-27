import {
	expect,
	test,
	type APIRequestContext,
	type Page,
	type PlaywrightWorkerArgs
} from '@playwright/test';
import type { AppSettings } from '$api/AppSettings';
import type { LoginResponse } from '$api/LoginResponse';
import type { Role } from '$api/Role';
import type { User } from '$api/User';
import {
	addDictionaryItem,
	createOrder,
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	uniq
} from './support/api';
import { signIn } from './support/ui';

// «Настройки» for a user without «settings_manage» (an imported user of MyWork 2, or a role of plan 8). The
// server of 4174 has an administrator: through the API it makes a role without the right and a user with
// it. Every section opens, the fields are disabled and say so, no request of the screen fails in a toast,
// and the counts that need the right are not shown as 0.

const ORIGIN = 'http://127.0.0.1:4174';
test.use({ baseURL: ORIGIN });

/** Test password of the user made here (fictional). */
const CLERK_PASSWORD = 'e2e-clerk-password';

async function ok<T>(response: Awaited<ReturnType<APIRequestContext['post']>>): Promise<T> {
	if (!response.ok()) {
		throw new Error(`${response.status()} ${response.url()}: ${await response.text()}`);
	}
	return (await response.json()) as T;
}

async function asAdmin(playwright: PlaywrightWorkerArgs['playwright']['request']) {
	const anonymous = await playwright.newContext({ baseURL: ORIGIN });
	const { token } = await ok<LoginResponse>(
		await anonymous.post('/api/v1/auth/login', {
			data: { login: E2E_ADMIN_LOGIN, password: E2E_ADMIN_PASSWORD, device_label: '' }
		})
	);
	await anonymous.dispose();
	return playwright.newContext({
		baseURL: ORIGIN,
		extraHTTPHeaders: { Authorization: `Bearer ${token}` }
	});
}

async function createClerk(admin: APIRequestContext) {
	const role = await ok<Role>(
		await admin.post('/api/v1/roles', {
			data: {
				name: uniq('Приёмщик'),
				permissions: [
					'orders_create',
					'orders_edit',
					'clients_view',
					'clients_create',
					'clients_edit'
				]
			}
		})
	);
	const login = uniq('clerk');
	await ok<User>(
		await admin.post('/api/v1/users', {
			data: {
				login,
				display_name: 'Приёмщик',
				role_id: role.id,
				password: CLERK_PASSWORD,
				can_sign_in: true,
				is_master: false
			}
		})
	);
	const brand = uniq('Бренд');
	await addDictionaryItem(admin, 'brand', brand);
	await createOrder(admin, { brand });
	return { login, brand, role };
}

/** A role without «settings_manage», a user with it, and a brand in one order; the login and the brand. */
async function makeClerk(playwright: PlaywrightWorkerArgs['playwright']['request']) {
	const admin = await asAdmin(playwright);
	try {
		return await createClerk(admin);
	} finally {
		await admin.dispose();
	}
}

const callout = (page: Page) => page.getByText('Изменять настройки может администратор');
const toasts = (page: Page) => page.getByRole('status', { name: 'Уведомления' });
/** «в 3 заказах», «в 0 заказах», «у 1 клиента»: a count of usage. */
const COUNT = /^(в|у) \d+ (заказ|клиент)/;

test('without «settings_manage» every section opens read-only, without failures and without counts', async ({
	page,
	playwright
}) => {
	const { login, brand } = await makeClerk(playwright.request);
	await signIn(page, login, CLERK_PASSWORD);
	const quiet = () => expect(toasts(page)).toHaveText('');

	await page.goto('/settings/general');
	await expect(callout(page)).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Название сервиса' })).toBeDisabled();
	await expect(page.getByRole('textbox', { name: 'Процент мастера' })).toBeDisabled();
	await expect(page.getByRole('button', { name: 'История ставок' })).toHaveCount(0);
	// The counter needs the right to be read: there is no empty field for it.
	await expect(page.getByRole('textbox', { name: 'Следующий номер заказа' })).toHaveCount(0);
	await quiet();

	await page.goto('/settings/orders');
	await expect(callout(page)).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Долгая диагностика, дней' })).toBeDisabled();
	await quiet();

	await page.goto('/settings/documents');
	await expect(callout(page)).toBeVisible();
	await expect(page.getByRole('link', { name: /^Изменить шаблон: / })).toHaveCount(0);
	await expect(page.getByRole('button', { name: /^Образец: / })).toHaveCount(8);
	for (const name of ['Фирма и реквизиты', 'Условия приёма', 'Условия выдачи']) {
		await page.getByRole('button', { name, exact: true }).press('Enter');
	}
	for (const name of [
		'Телефон сервиса',
		'Адрес и часы работы',
		'Реквизиты',
		'Условия приёма',
		'Условия выдачи'
	]) {
		const field = page.getByRole('textbox', { name, exact: true });
		await expect(field).not.toBeEditable();
		await field.focus();
		await expect(field).toBeFocused();
	}
	for (const name of ['Условия приёма', 'Условия выдачи']) {
		await expect(
			page.getByRole('switch', { name: name + ' с нумерацией и припиской' })
		).toBeDisabled();
	}
	await quiet();

	// «Печать» is this computer's, not the server's: no right is needed to set it up.
	await page.goto('/settings/print');
	await expect(page.getByText('Печать из браузера — через PDF')).toBeVisible();
	await expect(callout(page)).toHaveCount(0);
	await expect(page.getByRole('radio', { name: '40 × 30 мм' })).toBeEnabled();
	await quiet();

	await page.goto('/settings/dictionaries?kind=brand');
	await expect(callout(page)).toBeVisible();
	// The brand is in an order: not «в 0 заказах», no count at all.
	await expect(page.getByRole('main').getByText(brand, { exact: true })).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Добавить значение' })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Удалить' })).toHaveCount(0);
	await expect(page.getByRole('main').getByText(COUNT)).toHaveCount(0);
	await quiet();

	await page.goto('/settings/checklists');
	await expect(callout(page)).toBeVisible();
	await expect(page.getByText('Ноутбук', { exact: true })).toBeVisible();
	await expect(page.getByRole('button', { name: 'Новый шаблон' })).toHaveCount(0);
	await expect(page.getByRole('button', { name: /Редактировать Ноутбук/ })).toHaveCount(0);
	await quiet();

	await page.goto('/settings/statuses');
	await expect(callout(page)).toBeVisible();
	const kinds = page.getByRole('main').getByRole('combobox', { name: /^Вид статуса/ });
	await expect(kinds.first()).toBeDisabled();
	await expect(page.getByRole('main').getByText(COUNT)).toHaveCount(0);
	await quiet();

	await page.goto('/settings/points');
	await expect(callout(page)).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Название новой точки' })).toHaveCount(0);
	await expect(page.getByRole('main').getByText(COUNT)).toHaveCount(0);
	await quiet();

	const info = (await (await page.request.get('/api/v1/server-info')).json()) as {
		version: string;
	};
	await page.goto('/settings/about');
	await expect(callout(page)).toBeVisible();
	await expect(page.getByText(info.version, { exact: true })).toBeVisible();
	await expect(page.getByText('Не удалось загрузить сведения')).toHaveCount(0);
	await quiet();
});

test('приёмщик без управления настройками добавляет разъём только в свой заказ', async ({
	page,
	playwright
}) => {
	const { login, brand } = await makeClerk(playwright.request);
	await signIn(page, login, CLERK_PASSWORD);
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Ноутбук');
	await intake.getByRole('combobox', { name: /^Бренд/ }).fill(brand);
	await intake.getByRole('combobox', { name: /^Модель/ }).fill(uniq());
	await intake.getByRole('button', { name: 'Чек-лист', exact: true }).click();
	const wizard = page.getByRole('dialog', { name: 'Чек-лист устройства' });
	await wizard.getByRole('button', { name: 'Добавить разъём' }).click();
	await page.getByRole('button', { name: 'Добавить VGA', exact: true }).click();
	await expect(wizard.getByRole('group', { name: 'VGA' })).toBeVisible();
	await expect(wizard.getByRole('checkbox', { name: /шаблон/ })).toHaveCount(0);
	await wizard.getByRole('button', { name: 'Сохранить', exact: true }).click();
	await expect(wizard).toBeHidden();
	await expect(intake.getByRole('checkbox', { name: /шаблон/ })).toHaveCount(0);
	await intake.getByRole('button', { name: 'Чек-лист', exact: true }).click();
	await expect(wizard.getByRole('group', { name: 'VGA' })).toBeVisible();
});

async function openAsManager(page: Page, admin: APIRequestContext) {
	const clerk = await createClerk(admin);
	let role = clerk.role;
	const grant = async (allowed: boolean) => {
		const permissions = allowed
			? [...clerk.role.permissions, 'settings_manage']
			: clerk.role.permissions;
		role = await ok<Role>(
			await admin.patch(`/api/v1/roles/${role.id}?version=${role.version}`, {
				data: { permissions }
			})
		);
	};
	await grant(true);
	await signIn(page, clerk.login, CLERK_PASSWORD);
	await page.goto('/settings/documents');
	return grant;
}

test('после отзыва права на другом рабочем месте договор остаётся до проверки и явного повтора', async ({
	page,
	playwright,
	browserName
}) => {
	const admin = await asAdmin(playwright.request);
	const path = '/api/v1/settings';
	// На общем сервере браузеры меняют разные договоры и возвращают только свой.
	const intake = browserName === 'chromium';
	const field = intake ? 'intake_terms' : 'issue_terms';
	const formatted = intake ? 'intake_terms_formatted' : 'issue_terms_formatted';
	const label = intake ? 'Условия приёма' : 'Условия выдачи';
	const draft = uniq('Моя редакция');
	const before = await ok<AppSettings>(await admin.get(path));
	try {
		const grant = await openAsManager(page, admin);
		await page.getByRole('button', { name: label, exact: true }).click();
		const input = page.getByRole('textbox', { name: label, exact: true });
		await expect(input).toBeEditable();
		const attempts: number[] = [];
		page.on('response', (response) => {
			if (response.request().method() === 'PATCH' && response.url().endsWith(path))
				attempts.push(response.status());
		});
		await grant(false);
		await input.fill(draft);
		await expect.poll(() => attempts).toEqual([403]);
		await input.blur();
		await page.getByRole('button', { name: 'Образец: Акт приёма', exact: true }).click();
		const sample = page.getByRole('dialog', { name: 'Образец · Акт приёма', exact: true });
		await expect(sample).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(sample).toBeHidden();
		expect(attempts).toEqual([403]);
		await expect(input).toHaveValue(draft);
		await expect(input).not.toBeEditable();
		await expect(page.getByRole('link', { name: /^Изменить шаблон: / })).toHaveCount(0);
		await page
			.getByRole('navigation', { name: 'Разделы настроек' })
			.getByRole('link', { name: 'Общие', exact: true })
			.click();
		await page.getByRole('alertdialog').getByRole('button', { name: 'Отмена' }).click();
		await expect(input).toHaveValue(draft);
		expect(attempts).toEqual([403]);
		await grant(true);
		await page.getByRole('button', { name: 'Проверить права' }).click();
		await expect(input).toBeEditable();
		await input.focus();
		await input.blur();
		expect((await ok<AppSettings>(await admin.get(path)))[field]).toBe(before[field]);
		await page.getByRole('button', { name: 'Повторить', exact: true }).click();
		await expect.poll(() => attempts).toEqual([403, 200]);
		await expect(page.getByRole('status').filter({ hasText: /^Сохранено$/ })).toBeVisible();
		await expect(input).toHaveValue(draft);
		expect((await ok<AppSettings>(await admin.get(path)))[field]).toBe(draft);
	} finally {
		try {
			const current = await ok<AppSettings>(await admin.get(path));
			if (current[field] === draft) {
				const data = {
					[field]: before[field],
					[`${field}_guard`]: {
						expected: { text: draft, formatted: current[formatted] },
						formatted: before[formatted]
					}
				};
				expect((await admin.patch(path, { data })).ok()).toBe(true);
			}
		} finally {
			await admin.dispose();
		}
	}
});

test('повтор после 403 сохраняет адрес, дописанный до ответа сервера, без открытия образца', async ({
	page,
	playwright
}) => {
	const admin = await asAdmin(playwright.request);
	const path = '/api/v1/settings';
	const first = `https://${uniq('first')}.example`;
	const latest = `https://${uniq('latest')}.example`;
	const before = await ok<AppSettings>(await admin.get(path));
	const pending = Promise.withResolvers<number>();
	const release = Promise.withResolvers<void>();
	const patches: unknown[] = [];
	try {
		const grant = await openAsManager(page, admin);
		await page.getByRole('button', { name: 'Ссылки и QR-коды', exact: true }).click();
		const input = page.getByRole('textbox', {
			name: 'Сайт для проверки статуса заказа',
			exact: true
		});
		await expect(input).toBeEditable();
		await page.route('**/api/v1/settings', async (route) => {
			if (route.request().method() !== 'PATCH') return route.continue();
			patches.push(route.request().postDataJSON());
			if (patches.length !== 1) return route.continue();
			const response = await route.fetch();
			pending.resolve(response.status());
			await release.promise;
			await route.fulfill({ response });
		});
		await grant(false);
		await input.fill(first);
		await input.press('Enter');
		expect(await pending.promise).toBe(403);
		await input.fill(latest);
		await expect(input).toBeFocused();
		release.resolve();
		await expect(input).not.toBeEditable();
		await expect(input).toHaveValue(latest);
		const check = page.getByRole('button', { name: 'Проверить права' });
		await expect(check).toBeEnabled();
		await grant(true);
		await check.click();
		await expect(input).toBeEditable();
		expect(patches).toEqual([{ status_url: first }]);
		const retry = page.waitForResponse(
			(response) => response.url().endsWith(path) && response.request().method() === 'PATCH'
		);
		await page.getByRole('button', { name: 'Повторить', exact: true }).click();
		const saved = await retry;
		expect(saved.request().postDataJSON()).toEqual({ status_url: latest });
		expect(saved.status()).toBe(200);
		expect(((await saved.json()) as AppSettings).status_url).toBe(latest);
		await expect(page.getByRole('status').filter({ hasText: /^Сохранено$/ })).toBeVisible();
		expect(patches).toEqual([{ status_url: first }, { status_url: latest }]);
	} finally {
		release.resolve();
		try {
			const current = await ok<AppSettings>(await admin.get(path));
			if (current.status_url === first || current.status_url === latest) {
				await ok<AppSettings>(await admin.patch(path, { data: { status_url: before.status_url } }));
			}
		} finally {
			await admin.dispose();
		}
	}
});
