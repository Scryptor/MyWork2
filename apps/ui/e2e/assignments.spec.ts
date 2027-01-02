import { expect, test as base } from '@playwright/test';
import type { ServerInfo } from '$api/ServerInfo';
import type { Role } from '$api/Role';
import { E2E_ADMIN_PASSWORD, sessionToken, uniq } from './support/api';
import { adminOrigin } from './support/fresh';
import { signIn, signInAdmin } from './support/ui';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(adminOrigin('assignments', browserName))
});

test('two employees share one checklist across desktop and phone', async ({
	page,
	browser,
	baseURL
}) => {
	await signInAdmin(page);
	const nav = page.getByRole('navigation', { name: 'Разделы' });
	const board = nav.getByRole('link', { name: 'Поручения' });
	await expect(board).toBeVisible();

	const headers = { Authorization: `Bearer ${await sessionToken(page)}` };
	const roles: Role[] = await (await page.request.get('/api/v1/roles', { headers })).json();
	const technician = roles.find((role) => role.name === 'Мастер')!;
	const names = [uniq('Анна'), uniq('Илья')];
	const logins = [uniq('anna'), uniq('ilya')];
	for (const [i, name] of names.entries()) {
		const response = await page.request.post('/api/v1/users', {
			headers,
			data: {
				display_name: name,
				login: logins[i],
				password: E2E_ADMIN_PASSWORD,
				role_id: technician.id,
				can_sign_in: true,
				is_master: true
			}
		});
		await expect(response).toBeOK();
	}

	await board.click();
	await expect(page.getByRole('radio', { name: 'Мне', exact: true })).toBeChecked();
	await page.getByRole('button', { name: 'Дать поручение' }).click();
	const form = page.getByRole('dialog');
	const title = uniq('Передать возвраты курьеру');
	await form.getByRole('textbox', { name: 'Название' }).fill(title);
	for (const name of names) await form.getByRole('checkbox', { name, exact: true }).check();
	await form.getByRole('textbox', { name: 'Шаги' }).fill('Собрать коробки\nПередать курьеру');
	await form.getByRole('checkbox', { name: 'Срочно', exact: true }).check();
	await form.getByRole('button', { name: 'Дать поручение' }).click();
	await expect(form).toBeHidden();

	const task = page.getByRole('button', { name: title, exact: true });
	await task.click({ button: 'right' });
	await expect(page.getByRole('menuitem', { name: 'Отметить выполненным' })).toHaveCount(0);
	await page.getByRole('menuitem', { name: 'Показать шаги' }).click();
	await expect(page.getByRole('heading', { name: 'Шаги' })).toBeFocused();
	await task.click({ button: 'right' });
	await page.getByRole('menuitem', { name: 'Создать похожее поручение…' }).click();
	await expect(form.getByRole('textbox', { name: 'Название' })).toHaveValue(title);
	await expect(form.getByRole('textbox', { name: 'Шаги' })).toHaveValue(
		'Собрать коробки\nПередать курьеру'
	);
	await expect(form.getByRole('checkbox', { name: 'Срочно', exact: true })).toBeChecked();
	for (const name of names)
		await expect(form.getByRole('checkbox', { name, exact: true })).not.toBeChecked();
	await page.keyboard.press('Escape');
	await expect(form).toBeHidden();

	const phone = await browser.newContext({ baseURL, viewport: { width: 390, height: 844 } });
	try {
		const employee = await phone.newPage();
		await signIn(employee, logins[0]!, E2E_ADMIN_PASSWORD);
		await employee.getByRole('button', { name: 'Ещё', exact: true }).click();
		await employee
			.getByRole('dialog', { name: 'Ещё' })
			.getByRole('link', { name: 'Поручения' })
			.click();
		await employee.getByRole('button', { name: title, exact: true }).click();
		await employee.getByRole('checkbox', { name: 'Собрать коробки' }).check();
		await expect(employee.getByText('1 из 2', { exact: true })).toBeVisible();
		expect(
			await employee.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
		).toBe(true);
	} finally {
		await phone.close();
	}

	const colleague = await browser.newContext({ baseURL });
	try {
		const employee = await colleague.newPage();
		await signIn(employee, logins[1]!, E2E_ADMIN_PASSWORD);
		await employee.goto('/assignments');
		await employee.getByRole('button', { name: title, exact: true }).click();
		await expect(employee.getByRole('checkbox', { name: 'Собрать коробки' })).toBeChecked();
		await employee.getByRole('checkbox', { name: 'Передать курьеру' }).check();
		await expect(
			employee
				.getByRole('region', { name: 'Карточка поручения' })
				.getByText('2 из 2', { exact: true })
		).toBeVisible();
	} finally {
		await colleague.close();
	}
	await page.goto('/assignments');
	await page.getByRole('radio', { name: 'Я поручил' }).click();
	await page.getByRole('button', { name: title, exact: true }).click();
	await expect(
		page.getByRole('region', { name: 'Карточка поручения' }).getByText('2 из 2', { exact: true })
	).toBeVisible();
});

test('a pinned notice and a whole-shift assignment are visible together', async ({ page }) => {
	await signInAdmin(page);
	await page.goto('/assignments');
	const title = uniq('Сдать кассу');
	const notice = uniq('Курьер приедет после обеда');
	await page.getByRole('button', { name: 'Закрепить объявление' }).click();
	const form = page.getByRole('dialog');
	await form.getByRole('textbox', { name: 'Текст объявления' }).fill(notice);
	await form.getByRole('button', { name: 'Сохранить' }).click();
	await expect(form).toBeHidden();
	await page.getByRole('button', { name: 'Дать поручение' }).click();
	await form.getByRole('textbox', { name: 'Название' }).fill(title);
	await form.getByRole('checkbox', { name: 'Вся смена' }).check();
	await form.getByRole('button', { name: 'Дать поручение' }).click();
	await expect(form).toBeHidden();
	await page.goto('/assignments');
	await expect(page.getByText(notice, { exact: true })).toBeVisible();
	await page.getByRole('button', { name: title, exact: true }).click();
	const saved = page.waitForResponse(
		(r) => r.request().method() === 'PUT' && r.url().endsWith('/completion')
	);
	await page.getByRole('checkbox', { name: 'Выполнено', exact: true }).check();
	expect((await saved).ok()).toBe(true);
	await page.reload();
	await expect(page.getByRole('checkbox', { name: 'Выполнено', exact: true })).toBeChecked();
});

test('компактный календарь выбирает крайний срок и сохраняет время', async ({ page }) => {
	await signInAdmin(page);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/assignments');
	await page.getByRole('button', { name: 'Дать поручение' }).click();
	const form = page.getByRole('dialog', { name: 'Дать поручение' });
	await form.getByRole('textbox', { name: 'Название' }).fill(uniq('Проверить поставку'));
	await form.getByRole('checkbox', { name: 'Вся смена' }).check();
	const date = form.getByRole('textbox', { name: 'Крайний срок' });
	const time = form.getByRole('textbox', { name: 'Время', exact: true });
	await date.fill('28.02.2028');
	const trigger = form.getByRole('button', { name: 'Открыть календарь' });
	await trigger.click();
	await time.click();
	await expect(time).toBeFocused();
	await page.keyboard.type('12:30');
	await trigger.click();
	const month = page.getByRole('grid', { name: 'Февраль 2028' });
	await expect(month).toBeInViewport({ ratio: 1 });
	await expect(page.getByRole('grid')).toHaveCount(1);
	// Поповер привязан ко всей рамке даты и оставляет поле доступным для ввода.
	const box = await trigger.evaluate((button) => {
		const { x, top, bottom } = button.closest('.mw-box')!.getBoundingClientRect();
		return { x, top, bottom };
	});
	const popup = page.getByRole('dialog', { name: 'Крайний срок' });
	await expect
		.poll(async () => {
			const rect = await popup.boundingBox();
			return (
				rect !== null &&
				Math.abs(rect.x - box.x) <= 1 &&
				(rect.y >= box.bottom || rect.y + rect.height <= box.top)
			);
		})
		.toBe(true);
	const nextMonth = page.getByRole('button', { name: 'Следующий месяц' });
	await nextMonth.focus();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('grid', { name: 'Март 2028' })).toBeVisible();
	await expect(nextMonth).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('grid', { name: 'Апрель 2028' })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(trigger).toBeFocused();
	await expect(date).toHaveValue('28.02.2028');
	await trigger.click();
	await expect(month.getByRole('button', { name: '28 февраля 2028 г.' })).toBeFocused();
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('Enter');
	await expect(month).toBeHidden();
	await expect(date).toHaveValue('29.02.2028');
	await expect(time).toHaveValue('12:30');
	await form.getByRole('button', { name: 'Дать поручение' }).click();
	const deadline = page
		.getByRole('region', { name: 'Карточка поручения' })
		.getByText('29 февраля 2028, 12:30');
	await expect(deadline).toBeVisible();
	await page.reload();
	await expect(deadline).toBeVisible();
});

test('deadline filters compose with urgency and survive a reload', async ({ page }) => {
	await signInAdmin(page);
	const headers = { Authorization: `Bearer ${await sessionToken(page)}` };
	const info: ServerInfo = await (await page.request.get('/api/v1/server-info')).json();
	const day = info.server_time.slice(0, 10);
	const late = uniq('Заказать термобумагу');
	const due = uniq('Подготовить возвраты');
	const normal = uniq('Проверить накладную');
	for (const [title, due_at, urgent] of [
		[late, '2000-01-01T10:00:00', true],
		[due, day + 'T23:59:59', true],
		[normal, day + 'T23:59:59', false]
	] as const) {
		await expect(
			await page.request.post('/api/v1/assignments', {
				headers,
				data: { title, due_at, urgent, whole_team: true }
			})
		).toBeOK();
	}
	await page.goto('/assignments');
	const row = (title: string) => page.getByRole('button', { name: title, exact: true });
	await page.getByRole('radio', { name: 'На сегодня', exact: true }).click();
	await expect(row(normal)).toBeVisible();
	await expect(row(late)).toHaveCount(0);
	await page.getByRole('checkbox', { name: 'Срочные', exact: true }).check();
	await expect(row(normal)).toHaveCount(0);
	await page.reload();
	await expect(row(due)).toBeVisible();
	await expect(page.getByRole('checkbox', { name: 'Срочные', exact: true })).toBeChecked();
	await page.getByRole('radio', { name: 'Просроченные', exact: true }).click();
	await expect(row(late)).toBeVisible();
	await expect(row(due)).toHaveCount(0);
});
