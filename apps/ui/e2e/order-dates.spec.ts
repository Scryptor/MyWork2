import { parseDate } from '@internationalized/date';
import { expect, test, type Page } from '@playwright/test';
import type { Order } from '$api/Order';
import type { ServerInfo } from '$api/ServerInfo';
import { fetchOrder, fetchPayments, uniq, uniqPhone } from './support/api';

async function openIntake(page: Page) {
	await page.keyboard.press('n');
	const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
	await expect(sheet.getByRole('combobox', { name: 'Телефон', exact: true })).toBeFocused();
	return sheet;
}

test('вчерашний приём сохраняет время кассира и печатает акт, следующее устройство принимают сейчас', async ({
	page,
	request
}) => {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	const sheet = await openIntake(page);
	const trigger = sheet.getByRole('button', { name: 'Изменить дату и время приёма' });
	await expect(trigger).toHaveText(/Дата приёма\s*Сейчас/);
	await expect(trigger).toHaveAttribute('aria-expanded', 'false');
	await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	const device = sheet.getByRole('combobox', { name: /^Тип устройства/ });
	await device.fill('Телефон');
	await sheet.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await sheet.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Приём'));
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
	await sheet.getByRole('textbox', { name: 'Предоплата' }).fill('500');

	await trigger.click();
	await expect(sheet.getByText(/Эта дата попадёт в акт приёма/)).toBeVisible();
	await expect(page.getByRole('listbox')).toHaveCount(0);
	await sheet.getByRole('button', { name: 'Вчера' }).click();
	const info: ServerInfo = await (await request.get('/api/v1/server-info')).json();
	const day = parseDate(info.server_time.slice(0, 10)).subtract({ days: 1 }).toString();
	const dotted = day.split('-').reverse().join('.');
	await sheet.getByRole('textbox', { name: 'Часы' }).fill('19');
	const minutes = sheet.getByRole('textbox', { name: 'Минуты' });
	await minutes.fill('50');
	const mod = await page.evaluate(() =>
		/Mac|iPhone|iPad/.test(navigator.platform) ? 'Meta' : 'Control'
	);
	await minutes.press(`${mod}+Enter`);
	await expect(trigger).toContainText(`${dotted} 19:50`);
	const paidAt = sheet.getByRole('textbox', { name: 'Время оплаты' });
	await expect(paidAt).toHaveValue('19:50');
	await expect(sheet.getByText(`Дата оплаты — ${dotted}`)).toBeVisible();
	await paidAt.fill('19:56');
	await page.keyboard.press('Escape');
	await expect(sheet).toBeHidden();
	await openIntake(page);
	await expect(trigger).toContainText(`${dotted} 19:50`);
	await trigger.click();
	await sheet.getByRole('button', { name: 'Увеличить минуты' }).click();
	await sheet.getByRole('button', { name: 'Применить' }).click();
	await expect(trigger).toContainText(`${dotted} 19:51`);
	await expect(paidAt).toHaveValue('19:56');

	await sheet.getByRole('switch', { name: 'Акт приёма' }).click();
	const saved = page.waitForResponse(
		(r) => r.request().method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders'
	);
	await sheet.getByRole('button', { name: 'Ещё устройство' }).click();
	const { id }: Order = await (await saved).json();
	const act = page.getByRole('dialog', { name: `Акт приёма · № ${id}`, exact: true });
	await expect(act.getByRole('img', { name: 'Страница 1 из 1' })).toHaveAttribute('src', /^blob:/);
	await page.keyboard.press('Escape');
	await expect(device).toBeFocused();
	await expect(trigger).toContainText('Сейчас');
	await expect(sheet.getByText(`Принят № ${id}`)).toBeVisible();
	expect((await fetchOrder(request, id)).received_at).toBe(`${day}T19:51:00`);
	expect((await fetchPayments(request, id)).payments).toMatchObject([
		{ day, payment_time: '19:56:00', amount: 50000 }
	]);
});

for (const created of [true, false]) {
	test(`обрыв связи ${created ? 'после' : 'до'} создания заказа и правка времени перед повтором`, async ({
		page,
		request
	}) => {
		await page.goto('/orders');
		await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
		const sheet = await openIntake(page);
		await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
		await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
		await sheet.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
		await sheet.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Связь'));
		await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Нет звука');
		await sheet.getByRole('textbox', { name: 'Предоплата' }).fill('500');
		const trigger = sheet.getByRole('button', { name: 'Изменить дату и время приёма' });
		await trigger.click();
		await sheet.getByRole('button', { name: 'Вчера' }).click();
		await sheet.getByRole('textbox', { name: 'Часы' }).fill('19');
		await sheet.getByRole('textbox', { name: 'Минуты' }).fill('50');
		const apply = sheet.getByRole('button', { name: 'Применить' });
		await apply.click();
		await sheet.getByRole('switch', { name: 'Акт приёма' }).click();

		let firstId: number | undefined;
		await page.route(
			'**/api/v1/orders',
			async (route) => {
				if (route.request().method() !== 'POST') return route.fallback();
				if (created) {
					const response = await route.fetch();
					await expect(response).toBeOK();
					firstId = ((await response.json()) as Order).id;
				}
				await route.abort();
			},
			{ times: 1 }
		);
		const accept = sheet.getByRole('button', { name: /^Принять/ });
		await accept.click();
		await expect(sheet.getByRole('alert')).toContainText('нет связи с сервером');
		await trigger.click();
		await sheet.getByRole('button', { name: 'Увеличить минуты' }).click();
		await apply.click();
		const retry = page.waitForResponse(
			(r) => r.request().method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders'
		);
		await accept.click();
		const { id }: Order = await (await retry).json();
		const act = page.getByRole('dialog', { name: `Акт приёма · № ${id}`, exact: true });
		if (created) {
			expect(id).toBe(firstId);
			await expect(sheet.getByText(/Изменения после первой попытки/)).toBeVisible();
			await expect(trigger).toContainText('19:51');
			await expect(act).toHaveCount(0);
		} else {
			await expect(sheet).toBeHidden();
			await expect(act).toBeVisible();
		}
		const time = created ? '19:50' : '19:51';
		expect((await fetchOrder(request, id)).received_at.slice(11, 16)).toBe(time);
		expect((await fetchPayments(request, id)).payments).toMatchObject([
			{ payment_time: `${time}:00`, amount: 50000 }
		]);
	});
}

test.describe('Приём на телефоне', () => {
	test.use({ viewport: { width: 360, height: 740 }, hasTouch: true });

	test('выбор из сетки и отмена по Escape оставляют форму открытой', async ({ page }) => {
		await page.goto('/orders');
		await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
		const sheet = await openIntake(page);
		const trigger = sheet.getByRole('button', { name: 'Изменить дату и время приёма' });
		await trigger.tap();
		await sheet.getByRole('button', { name: 'Вчера' }).tap();
		await sheet.getByRole('textbox', { name: 'Часы' }).tap();
		await sheet.getByRole('button', { name: 'Часы 19' }).tap();
		await sheet.getByRole('button', { name: 'Минуты 50' }).tap();
		await sheet.getByRole('button', { name: 'Применить' }).tap();
		await expect(trigger).toContainText('19:50');
		await trigger.tap();
		await sheet.getByRole('button', { name: 'Увеличить минуты' }).tap();
		await page.keyboard.press('Escape');
		await expect(trigger).toHaveAttribute('aria-expanded', 'false');
		await expect(trigger).toContainText('19:50');
		await expect(sheet.getByRole('button', { name: 'Назад' })).toBeVisible();
	});
});
