import { expect, test as base, type Locator } from '@playwright/test';
import {
	BinaryBitmap,
	DecodeHintType,
	HybridBinarizer,
	QRCodeReader,
	RGBLuminanceSource
} from '@zxing/library';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD, sessionToken } from './support/api';
import { adminOrigin } from './support/fresh';
import { emulateHost } from './support/mobile';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(adminOrigin('mobile', browserName))
});

// Телефон видит только изображение на экране. Читаем QR из снимка, включая реальные цвета и поля.
async function readLink(qr: Locator) {
	const image = await qr.screenshot({ animations: 'disabled' });
	const { pixels, width, height } = await qr.page().evaluate(async (png) => {
		const img = new Image();
		img.src = 'data:image/png;base64,' + png;
		await img.decode();
		const canvas = document.createElement('canvas');
		const width = (canvas.width = img.width);
		const height = (canvas.height = img.height);
		const ctx = canvas.getContext('2d')!;
		ctx.drawImage(img, 0, 0);
		const data = ctx.getImageData(0, 0, width, height).data;
		const pixels = Array.from({ length: width * height }, (_, i) => data[i * 4 + 1]!);
		return { pixels, width, height };
	}, image.toString('base64'));
	const source = new RGBLuminanceSource(Uint8ClampedArray.from(pixels), width, height);
	// Снимок уже вырезан по границам самого QR. Поиск кода в произвольной сцене
	// иногда принимает элементы рисунка за дополнительные угловые метки.
	const hints = new Map([[DecodeHintType.PURE_BARCODE, true]]);
	const bitmap = new BinaryBitmap(new HybridBinarizer(source));
	return new URL(new QRCodeReader().decode(bitmap, hints).getText());
}

test('Вход по QR с телефона одноразовый, сеансы телефона и компьютера независимы', async ({
	page,
	browser,
	baseURL
}) => {
	await page.goto('/settings/network');
	await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	const connect = page.getByRole('button', { name: 'Подключить телефон' });
	await expect(connect).toBeVisible();
	await emulateHost(page);
	await connect.click();
	const dialog = page.getByRole('dialog');
	const link = await readLink(dialog.getByRole('img', { name: 'QR-код для входа' }));
	expect(link.href).toMatch(/^https:\/\/192\.0\.2\.1:8443\/pair#[a-f0-9]{64}$/);
	const pin = await dialog.getByText(/^\d{6}$/).innerText();
	const context = await browser.newContext({
		baseURL,
		viewport: { width: 360, height: 720 },
		hasTouch: true
	});
	try {
		const phone = await context.newPage();
		async function enter() {
			await phone.goto(link.pathname + link.hash);
			await expect(phone).toHaveURL(/\/pair$/);
			await phone.getByLabel('Код с компьютера').fill(pin);
			await phone.getByRole('button', { name: 'Войти', exact: true }).tap();
		}
		await enter();
		await expect(phone).toHaveURL(/\/orders$/);
		const token = await sessionToken(phone);
		expect(token).toBeTruthy();
		expect(token).not.toBe(await sessionToken(page));
		await phone.reload();
		const more = phone.getByRole('button', { name: 'Ещё', exact: true });
		await expect(more).toBeVisible();
		expect(await sessionToken(phone)).toBe(token);
		const manifest = await context.request.get('/manifest.webmanifest');
		expect(manifest.headers()['content-type']).toContain('json');
		expect(await manifest.json()).toMatchObject({ start_url: '/orders', display: 'standalone' });
		await more.tap();
		await phone.getByRole('button', { name: 'Выйти' }).tap();
		await expect(phone).toHaveURL(/\/login$/);
		await enter();
		await expect(phone.getByText(/Не удалось войти/)).toBeVisible();
		expect(await sessionToken(phone)).toBeNull();
		await page.reload();
		await expect(connect).toBeVisible();
	} finally {
		await context.close();
	}
});
