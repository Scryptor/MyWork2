import { expect, test, type Page } from '@playwright/test';
import type { StockItem } from '$api/StockItem';
import type { StockRack } from '$api/StockRack';
import { createOrder, uniq } from './support/api';

test.use({ viewport: { width: 360, height: 720 }, hasTouch: true });

async function openScanner(page: Page) {
	const button = page.getByRole('button', { name: 'Сканировать штрихкод' });
	await expect(button).toBeInViewport();
	await expect(page.getByRole('button', { name: /Найти или выполнить/ })).toBeInViewport();
	const size = await button.boundingBox();
	expect(size?.width).toBeGreaterThanOrEqual(44);
	expect(size?.height).toBeGreaterThanOrEqual(44);
	await button.tap();
	return page.getByRole('dialog', { name: 'Сканер' });
}

/** Формируем кадры UPC-A по цифрам заказа, не подменяя сам декодер. */
async function syntheticCamera(page: Page, code: string) {
	await page.addInitScript((code) => {
		const left = [
			'0001101',
			'0011001',
			'0010011',
			'0111101',
			'0100011',
			'0110001',
			'0101111',
			'0111011',
			'0110111',
			'0001011'
		];
		const digits = [...code].map((n) => left[Number(n)]!);
		const right = digits
			.slice(6)
			.join('')
			.replace(/[01]/g, (bit) => (bit === '1' ? '0' : '1'));
		const bars = '101' + digits.slice(0, 6).join('') + '01010' + right + '101';
		Object.defineProperty(navigator, 'mediaDevices', {
			value: {
				getUserMedia: async () => {
					const canvas = document.createElement('canvas');
					canvas.width = 640;
					canvas.height = 360;
					const ctx = canvas.getContext('2d')!;
					const stream = canvas.captureStream(10);
					const draw = () => {
						ctx.fillStyle = 'white';
						ctx.fillRect(0, 0, 640, 360);
						ctx.fillStyle = 'black';
						[...bars].forEach((value, i) => {
							if (value === '1') ctx.fillRect(130 + i * 4, 90, 4, 180);
						});
						if (stream.active) requestAnimationFrame(draw);
					};
					draw();
					return stream;
				}
			}
		});
	}, code);
}

test('Заказ по штрихкоду на телефоне, при отсутствии камеры доступен ручной ввод', async ({
	page,
	request,
	browserName
}) => {
	const order = await createOrder(request, { model: uniq('Камера') });
	if (browserName === 'chromium') await syntheticCamera(page, order.barcode);
	else
		await page.addInitScript(() =>
			Object.defineProperty(navigator, 'mediaDevices', { value: undefined })
		);
	await page.goto('/orders');
	const scanner = await openScanner(page);
	if (browserName !== 'chromium') {
		await expect(scanner.getByText(/Камера недоступна/)).toBeVisible();
		await scanner
			.getByRole('textbox', { name: 'Штрихкод или номер заказа' })
			.fill('0' + order.barcode);
		await scanner.getByRole('button', { name: 'Найти' }).tap();
	}
	await expect(
		page.getByRole('dialog', { name: new RegExp('^№ ' + order.id + '(?![0-9])') })
	).toBeVisible();
	await expect(scanner).toBeHidden();
});

test('Ячейка и артикул, выбор количества, подтверждение и проверка нового места на складе', async ({
	page,
	request
}) => {
	await page.addInitScript(() =>
		Object.defineProperty(navigator, 'mediaDevices', { value: undefined })
	);
	const code = 'T' + uniq().slice(-6).toUpperCase();
	const rackResponse = await request.post('/api/v1/stock/racks', {
		data: { code, label: uniq('Шкаф'), shelves: 1, cells_per_shelf: 2, service_point_id: null }
	});
	expect(rackResponse.ok(), await rackResponse.text()).toBe(true);
	const rack = (await rackResponse.json()) as StockRack;
	const name = uniq('Кабель');
	const itemResponse = await request.post('/api/v1/stock', {
		data: {
			name,
			device_type: '',
			part_type: '',
			brand: '',
			model: '',
			color: '',
			note: '',
			quantity: 5,
			price: 0,
			restock_threshold: 0
		}
	});
	expect(itemResponse.ok(), await itemResponse.text()).toBe(true);
	const { id } = (await itemResponse.json()) as StockItem;
	const fresh = async () => (await (await request.get('/api/v1/stock/' + id)).json()) as StockItem;
	await page.goto('/orders');
	const scanner = await openScanner(page);
	await scanner.getByRole('radio', { name: 'Переместить' }).check();
	await scanner.getByRole('textbox', { name: 'Код ячейки' }).fill(code + '-2');
	await scanner.getByRole('button', { name: 'Далее' }).tap();
	await scanner.getByRole('textbox', { name: 'Артикул' }).fill(String(id));
	await scanner.getByRole('button', { name: 'Далее' }).tap();
	await expect(scanner.getByText(name)).toBeVisible();
	await scanner.getByRole('textbox', { name: 'Количество' }).fill('2');
	expect((await fresh()).places).toEqual([]);
	await scanner.getByRole('button', { name: 'Переместить' }).tap();
	await expect(scanner).toBeHidden();
	expect(await fresh()).toMatchObject({
		quantity: 5,
		unplaced: 3,
		places: [{ rack_id: rack.id, shelf: 1, cell: 2, quantity: 2 }]
	});
	await openScanner(page);
	await scanner.getByRole('radio', { name: 'Товар' }).check();
	await scanner.getByRole('textbox', { name: 'Артикул' }).fill(String(id));
	await scanner.getByRole('button', { name: 'Найти' }).tap();
	await expect(page.getByRole('dialog', { name })).toContainText(code + '-2');

	// Шкаф создан без точки. На том же стенде уже могут быть шкафы других филиалов.
	await page.goto('/stock?view=map&point=none');
	await page.getByRole('button', { name: code + '-2, 1 позиция', exact: true }).tap();
	const cell = page.getByRole('dialog', { name: 'Ячейка ' + code + '-2' });
	await expect(cell.getByText(name)).toBeVisible();
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
});
