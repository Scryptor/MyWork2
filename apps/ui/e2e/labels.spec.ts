import { randomBytes } from 'node:crypto';
import { join } from 'node:path';
import {
	expect,
	test as base,
	type Page,
	type APIRequestContext,
	type APIResponse
} from '@playwright/test';
import type { LabelCatalog } from '$api/LabelCatalog';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelJob } from '$api/LabelJob';
import type { VersionedId } from '$api/VersionedId';
import type { LabelTemplate } from '$api/LabelTemplate';
import type { LabelWork } from '$api/LabelWork';
import type { StockItem } from '$api/StockItem';
import { ownOrigin } from './support/fresh';
import { createOrder, uniq } from './support/api';
import { mod, orderPanel } from './support/ui';
import { readLink } from './support/mobile';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('labels', browserName))
});
test.use({ screen: { width: 1440, height: 900 }, viewport: { width: 1440, height: 900 } });
const path = '/api/v1/labels/';
async function ok<T>(response: APIResponse): Promise<T> {
	expect(response.ok(), response.url() + ' ' + response.status()).toBe(true);
	return response.status() === 204 ? (undefined as T) : response.json();
}
async function toggle(r: APIRequestContext, enabled = true) {
	await ok(await r.put(path + 'state', { data: { enabled } }));
}
/** Сторона компьютера с принтером. Резервируем результат настоящего рендера, не подменяя ответы страницы. */
function executor(r: APIRequestContext) {
	const key = randomBytes(32).toString('hex');
	return async <T>(action: string, data: unknown) =>
		ok<T>(
			await r.post(path + 'executor/' + action, {
				headers: { authorization: 'Label ' + key, 'content-type': 'application/json' },
				data: JSON.stringify(data)
			})
		);
}
async function emulator(r: APIRequestContext, name: string) {
	const worker = executor(r);
	const { profiles } = await ok<LabelCatalog>(await r.get(path + 'catalog'));
	const profile = profiles.find((p) => p.width_mm === 58 && p.height_mm === 40)!;
	const p = await ok<LabelPrinter>(
		await r.post(path + 'printers', {
			data: {
				id: null,
				version: 0,
				name,
				station: 'Приёмка',
				profile,
				shared: true,
				emulator: true
			}
		})
	);
	const ticket = await ok<string>(
		await r.post(path + 'pair', { data: { id: p.id, version: p.version } })
	);
	await worker('pair', { ticket, device_key: randomBytes(32).toString('hex') });
	const ready = () => worker('heartbeat', 'ready');
	await ready();
	return {
		ready,
		async finish(copies: number, pages: number, outcome: 'complete' | 'unknown' = 'complete') {
			const work = await worker<LabelWork>('reserve', {});
			expect(work).not.toBeNull();
			expect(work.copies).toBe(copies);
			expect(work.pages).toHaveLength(pages);
			const width = Math.round((58 * profile.dpi) / 25.4);
			// Для 58 × 40 мм при 300 dpi протокол оставляет последнюю строку пустой.
			const height = Math.round((40 * profile.dpi) / 25.4) - 1;
			for (const value of work.pages) {
				const bytes = Buffer.from(value, 'base64');
				expect(bytes.length).toBe(Math.ceil(width / 8) * height);
				expect(bytes.some((n) => n !== 0)).toBe(true);
			}
			await worker('start', work.claim);
			await worker('finish', { claim: work.claim, outcome });
			expect(await worker('reserve', {})).toBeNull();
		}
	};
}
async function choose(page: Page, name: string, printer: string) {
	await page.getByRole('combobox', { name, exact: true }).click();
	await page
		.getByRole('option', { name: 'Эмулятор · ' + printer + ' · Приёмка', exact: true })
		.click();
}
async function shot(page: Page, name: string) {
	const out = process.env.MW_E2E_LABEL_SCREENSHOTS;
	if (out)
		await page.screenshot({
			path: join(out, name + '-' + test.info().project.name + '.png'),
			animations: 'disabled'
		});
}
async function fits(page: Page) {
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
		true
	);
}
test('системный принтер, выбор очереди и рулона, пробная печать и история передачи в ОС', async ({
	page,
	request
}) => {
	await toggle(request);
	await page.goto('/settings/print');
	const labels = page.getByRole('link', { name: /^Этикетки/ });
	await expect(labels).toBeVisible();

	// Подменяем только локальный мост. Билеты, подтверждение, растры и очередь выдаёт тестовый сервер.
	const worker = executor(request);
	const queue = 'NIIMBOT B1 Pro (USB)';
	const name = 'Этикетки у кассы';
	const station = 'Приёмка';
	let localId: number | undefined;
	let proofs = 0;
	await page.exposeFunction(
		'labelPrinterCommand',
		async (
			command: string,
			args: { printer: VersionedId; target: unknown; id: number; ticket: string }
		) => {
			if (command === 'list_printers')
				return [
					{ name: 'Офисный принтер А4', is_default: true },
					{ name: queue, is_default: false }
				];
			if (command === 'thermal_local') return localId ? [localId] : [];
			if (command === 'thermal_bind') {
				expect(args.target).toEqual({ kind: 'system', name: queue });
				const ticket = await ok<string>(
					await request.post(path + 'pair', { data: { ...args.printer, system: true } })
				);
				const paired = await worker<LabelPrinter>('pair', {
					ticket,
					device_key: randomBytes(32).toString('hex')
				});
				localId = paired.id;
				return worker<LabelPrinter>('heartbeat', 'ready');
			}
			if (command === 'thermal_queues') return localId ? [{ id: localId, name: queue }] : [];
			if (command === 'thermal_prove' && localId && args.id === localId) {
				proofs++;
				return worker<string>('prove', { ticket: args.ticket });
			}
			throw new Error('Неожиданная команда ' + command);
		}
	);
	await page.evaluate(() => {
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: { invoke: Reflect.get(window, 'labelPrinterCommand') }
		});
	});

	await labels.click();
	await page.setViewportSize({ width: 900, height: 760 });
	await page.getByRole('tab', { name: 'Принтеры' }).click();
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	const radio = (name: string) => page.getByRole('radio', { name, exact: true });
	const field = (name: string) => page.getByRole('textbox', { name, exact: true });
	await button('Добавить принтер').click();
	await expect(radio('Через драйвер')).toBeChecked();
	await expect(radio('Офисный принтер А4')).not.toBeChecked();
	await expect(radio(queue)).not.toBeChecked();
	await radio(queue).check();
	await shot(page, 'driver-choice');
	await field('Ширина, мм').fill('40');
	await field('Высота, мм').fill('30');
	await radio('300 dpi').check();
	await field('Название принтера').fill(name);
	await field('Рабочее место').fill(station);
	const connect = button('Сохранить и подключить');
	await expect(connect).toBeEnabled();
	await expect(radio(queue)).toBeChecked();
	await expect(field('Ширина, мм')).toHaveValue('40');
	await expect(field('Высота, мм')).toHaveValue('30');
	await expect(radio('300 dpi')).toBeChecked();
	await fits(page);
	await shot(page, 'driver-setup');

	const saved = page.waitForResponse(
		(r) => r.url().endsWith(path + 'printers') && r.request().method() === 'POST'
	);
	await connect.click();
	const registration = await saved;
	expect(registration.ok()).toBe(true);
	const printer: LabelPrinter = await registration.json();
	expect(printer).toMatchObject({
		system: true,
		emulator: false,
		shared: false,
		pending: false,
		name,
		station,
		profile: { width_mm: 40, height_mm: 30, dpi: 300, darkness: null, speed: null }
	});
	await expect(page.getByText('Очередь доступна', { exact: true })).toBeVisible();
	await expect(page.getByText(queue, { exact: true })).toBeVisible();
	expect(localId).toBe(printer.id);
	const probe = button('Пробная печать');
	await expect(probe).toBeEnabled();
	await probe.scrollIntoViewIfNeeded();
	await fits(page);
	await shot(page, 'driver-connected');

	await probe.click();
	await expect(page.getByText(/Сверьте рамку на этикетке/)).toBeVisible();
	await expect(page.getByText(/по фото проб/i)).toHaveCount(0);
	const preview = page.getByRole('region', { name: 'Предпросмотр этикетки' });
	await field('Число проб').fill('1');
	await field('Пометка').fill(uniq('Проба'));
	await expect(preview.getByRole('img')).toBeVisible();
	await expect(preview.getByText('1 шт.', { exact: true })).toBeVisible();
	const send = button('Печатать пробу');
	await expect(send).toBeEnabled();
	expect(proofs).toBe(0);
	expect(await worker('reserve', {})).toBeNull();
	const sent = page.waitForResponse(
		(r) => r.url().endsWith(path + 'jobs') && r.request().method() === 'POST'
	);
	await send.click();
	const answer = await sent;
	expect(answer.ok()).toBe(true);
	const job: LabelJob = await answer.json();
	expect(proofs).toBe(1);
	expect(job).toMatchObject({ printer_id: printer.id, count: 1, status: 'queued' });
	const work = await worker<LabelWork>('reserve', {});
	expect(work).toMatchObject({
		probe: true,
		copies: 1,
		claim: { job_id: job.id },
		profile: { width_mm: 40, height_mm: 30, dpi: 300 }
	});
	expect(work.pages).toHaveLength(1);
	const raster = Buffer.from(work.pages[0]!, 'base64');
	// Для 40 × 30 мм при 300 dpi ширина 472 точки, из 354 строк последняя пустая.
	expect(raster).toHaveLength(59 * 353);
	expect(raster.some((byte) => byte !== 0)).toBe(true);
	await worker('start', work.claim);
	await worker('finish', { claim: work.claim, outcome: 'complete' });
	expect(await worker('reserve', {})).toBeNull();
	const status = 'Передано в очередь печати';
	await expect(preview.getByText(status, { exact: true })).toBeVisible();
	await expect(send).toBeDisabled();
	await page.getByRole('tab', { name: 'История' }).click();
	const row = page.locator('.lbl-line').filter({ hasText: '№ ' + job.id + ' · ' });
	await expect(row).toContainText(name + ' · ' + station);
	await expect(row.getByText(status, { exact: true })).toBeVisible();
	await expect(row.getByText('Печать подтверждена', { exact: true })).toHaveCount(0);
});
test('выключатель мастерской, быстрая печать и проверка ленты при потере результата', async ({
	page,
	request
}) => {
	await toggle(request, false);
	await page.goto('/settings/print');
	const enabled = page.getByRole('switch', { name: 'Раздел «Этикетки»' });
	const link = page.getByRole('link', { name: /^Этикетки/ });
	await expect(enabled).toBeEnabled();
	await expect(link).toHaveCount(0);
	await enabled.click();
	await expect(link).toBeVisible();
	const printer = await emulator(request, 'Сервис');
	await expect(page.getByRole('combobox', { name: 'Печатать наклейки MyWork' })).toHaveText(
		/Как раньше/
	);
	await link.click();
	await choose(page, 'Термопринтер', 'Сервис');
	const field = page.getByRole('textbox', { name: 'Текст', exact: true });
	await field.fill('NE555P\nТаймер · DIP-8');
	const send = page.getByRole('button', { name: 'В эмулятор', exact: true });
	await expect(send).toBeEnabled();
	const preview = page.getByRole('region', { name: 'Предпросмотр этикетки' });
	await expect(preview.getByRole('img')).toBeVisible();
	await fits(page);
	await shot(page, 'quick');
	const sent = page.waitForResponse(
		(r) => r.url().endsWith(path + 'jobs') && r.request().method() === 'POST'
	);
	await printer.ready();
	await field.press((await mod(page)) + '+Enter');
	expect((await sent).ok()).toBe(true);
	await printer.finish(1, 1, 'unknown');
	await expect(
		preview.getByText('Результат неизвестен. Проверьте ленту', { exact: true })
	).toBeVisible();
	await expect(send).toBeDisabled();
	await page.getByRole('tab', { name: 'История' }).click();
	await expect(page.getByText(/№ \d+ · Эмулятор · Сервис · Приёмка/)).toBeVisible();
	await expect(page.getByText(/Результат неизвестен/).first()).toBeVisible();
	await page.getByRole('button', { name: 'Повторить', exact: true }).first().click();
	const repeat = page.getByRole('dialog', { name: 'Повторить печать' });
	await expect(repeat.getByRole('img')).toBeVisible();
	await expect(repeat.getByRole('button', { name: 'В эмулятор' })).toBeDisabled();
});
test('наклейка заказа, выбранные страницы партии, возврат к PDF и карте шкафа', async ({
	page,
	request
}) => {
	await toggle(request);
	const printer = await emulator(request, 'Заказы');
	const model = 'Плата MX-20';
	const first = await createOrder(request, { model });
	await createOrder(request, { model });
	await createOrder(request, { model });
	await page.goto('/settings/print');
	await choose(page, 'Печатать наклейки MyWork', 'Заказы');
	await expect(page.getByRole('switch', { name: 'Автопечать наклейки при приёме' })).toHaveCount(0);
	await shot(page, 'settings');
	await page.goto('/orders?q=' + encodeURIComponent(model) + '&chips=all');
	const grid = page.getByRole('grid', { name: 'Заказы' });
	await grid
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(first.id), exact: true }) })
		.getByRole('gridcell')
		.nth(3)
		.click();
	const order = orderPanel(page, first.id);
	await order.getByRole('button', { name: 'Печать' }).click();
	await page.getByRole('menuitem', { name: 'Наклейка', exact: true }).click();
	const single = page.getByRole('dialog', { name: 'Наклейка заказа №' + first.id });
	await expect(single.getByRole('button', { name: 'В эмулятор' })).toBeEnabled();
	await single.getByRole('button', { name: 'Обычный предпросмотр и PDF' }).click();
	const standard = page.getByRole('dialog', { name: 'Наклейка · № ' + first.id });
	await expect(standard.getByRole('button', { name: 'Сохранить PDF' })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(order).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(order).toBeHidden();
	await grid.getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	const bar = page.getByRole('region', { name: 'Выбранные строки' });
	await expect(bar).toContainText('Выбрано 3');
	await bar.getByRole('button', { name: 'Печать' }).click();
	await page.getByRole('menuitem', { name: 'Наклейки на термопринтер' }).click();
	const batch = page.getByRole('dialog', { name: 'Наклейки заказов' });
	await expect(batch.getByText('1 из 3')).toBeVisible();
	await batch.getByRole('textbox', { name: 'Страницы' }).fill('1,3');
	await batch.getByRole('textbox', { name: 'Копий' }).fill('2');
	await expect(batch.getByText('2 × 2 = 4 шт.')).toBeVisible();
	await batch.getByRole('button', { name: 'Следующая этикетка' }).click();
	await expect(batch.getByText('2 из 2')).toBeVisible();
	await printer.ready();
	const sent = page.waitForResponse(
		(r) => r.url().endsWith(path + 'jobs') && r.request().method() === 'POST'
	);
	await batch.getByRole('button', { name: 'В эмулятор' }).click();
	expect((await sent).ok()).toBe(true);
	await printer.finish(2, 2);
	await expect(batch.getByText('Печать подтверждена')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(bar).toContainText('Выбрано 3');
	await ok(
		await request.post('/api/v1/stock/racks', {
			data: {
				code: 'R17',
				label: 'Микросхемы',
				shelves: 2,
				cells_per_shelf: 3,
				service_point_id: null
			}
		})
	);
	await page.goto('/stock?view=map&point=none');
	await page.getByRole('button', { name: /Наклейки шкафа.*R17/ }).click();
	const rack = page.getByRole('dialog', { name: 'Наклейки шкафа' });
	// Первая наклейка для шкафа, ещё шесть для ячеек.
	await expect(rack.getByText('Шкаф R17')).toBeVisible();
	await expect(rack.getByText('1 из 7')).toBeVisible();
	await rack.getByRole('textbox', { name: 'Страницы' }).fill('2-4');
	await expect(rack.getByText('1 из 3')).toBeVisible();
	await expect(rack.getByRole('textbox', { name: 'Копий' })).toHaveCount(0);
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: /R17-1-2,/ }).click();
	const cell = page.getByRole('dialog', { name: 'Ячейка R17-1-2' });
	await cell.getByRole('button', { name: 'Печать наклейки' }).click();
	const label = page.getByRole('dialog', { name: 'Наклейка ячейки' });
	await expect(label.getByText('Ячейка R17-1-2')).toBeVisible();
	await expect(label.getByRole('button', { name: 'В эмулятор' })).toBeEnabled();
	await page.keyboard.press('Escape');
	await expect(cell).toBeVisible();
});
test.describe('телефон', () => {
	test.use({
		hasTouch: true,
		viewport: { width: 360, height: 800 },
		screen: { width: 360, height: 800 }
	});
	test('этикетка с артикулом, явным местом и ценой из карточки, возврат через сканер', async ({
		page,
		request
	}) => {
		await toggle(request);
		const printer = await emulator(request, 'Детали');
		const rack = await ok<{ id: number }>(
			await request.post('/api/v1/stock/racks', {
				data: {
					code: 'IC',
					label: 'Детали',
					shelves: 1,
					cells_per_shelf: 3,
					service_point_id: null
				}
			})
		);
		const name = 'Микросхема NE555P';
		let item = await ok<StockItem>(
			await request.post('/api/v1/stock', {
				data: {
					name,
					device_type: '',
					part_type: '',
					brand: '',
					model: '',
					color: '',
					note: '',
					quantity: 5,
					price: 12700,
					restock_threshold: 0
				}
			})
		);
		const url = '/api/v1/stock/' + item.id;
		for (const cell of [1, 3])
			item = await ok<StockItem>(
				await request.post(url + '/places', {
					data: { version: item.version, quantity: 2, place: { rack_id: rack.id, shelf: 1, cell } }
				})
			);
		await page.addInitScript(() =>
			Object.defineProperty(navigator, 'mediaDevices', { value: undefined })
		);
		await page.goto('/stock?item=' + item.id);
		const panel = page.getByRole('dialog', { name });
		await panel.getByRole('button', { name: 'Этикетка', exact: true }).tap();
		const label = page.getByRole('dialog', { name: 'Этикетка позиции' });
		const place = label.getByRole('combobox', { name: 'Место хранения' });
		await expect(place).toHaveText(/Без ячейки/);
		const price = label.getByRole('textbox', { name: 'Цена на этикетке' });
		await expect(price).toHaveValue('');
		await choose(page, 'Термопринтер', 'Детали');
		await place.tap();
		await page.getByRole('option', { name: 'IC-3', exact: true }).tap();
		await price.fill('249');
		await price.blur();
		const button = label.getByRole('button', { name: 'В эмулятор' });
		await expect(button).toBeEnabled();
		const code = label.locator('bdi').filter({ hasText: String(item.id) });
		await expect(code).toHaveText(String(item.id));
		const article = await code.innerText();
		await fits(page);
		await shot(page, 'stock');
		await printer.ready();
		const answer = page.waitForResponse(
			(r) => r.url().endsWith(path + 'jobs') && r.request().method() === 'POST'
		);
		await button.tap();
		expect((await answer).ok()).toBe(true);
		await printer.finish(1, 1);
		await expect(label.getByText('Печать подтверждена')).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(panel).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(panel).toBeHidden();
		expect(await ok<StockItem>(await request.get(url))).toEqual(item);
		await page.getByRole('button', { name: 'Сканировать штрихкод' }).tap();
		const scanner = page.getByRole('dialog', { name: 'Сканер' });
		await scanner.getByRole('radio', { name: 'Товар' }).check();
		await scanner.getByRole('textbox', { name: 'Артикул' }).fill(article);
		await scanner.getByRole('button', { name: 'Найти' }).tap();
		await expect(panel).toContainText('IC-3');
		await expect(page).toHaveURL(new RegExp('item=' + item.id + '(\\D|$)'));
	});
});
test('значок в быстрой форме и слое QR сохраняется вместе с данными этикетки', async ({
	page,
	request
}) => {
	await toggle(request);
	const name = uniq('QR');
	await emulator(request, name);
	await page.goto('/labels');
	await choose(page, 'Термопринтер', name);
	const link = 'https://example.test/qr';
	const stage = page.getByRole('region', { name: 'Предпросмотр этикетки' });
	const image = stage.getByRole('img');
	const ready = stage.getByRole('button', { name: 'В эмулятор', exact: true });
	const radio = (name: string) => page.getByRole('radio', { name, exact: true });
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	const save = async (title: string) => {
		await button('Сохранить шаблон').click();
		const dialog = page.getByRole('dialog', { name: 'Сохранить шаблон' });
		await dialog.getByRole('textbox', { name: 'Название шаблона' }).fill(title);
		await dialog.getByRole('button', { name: 'Сохранить', exact: true }).click();
		await expect(dialog).toBeHidden();
		const templates = await ok<LabelTemplate[]>(await request.get(path + 'templates'));
		return templates.find((t) => t.name === title)!.spec;
	};
	await page.getByRole('combobox', { name: 'Форма этикетки' }).click();
	await page.getByRole('option', { name: 'QR / DataMatrix' }).click();
	await page.getByRole('textbox', { name: 'Данные', exact: true }).fill(link);
	await page.getByRole('textbox', { name: 'Подпись', exact: true }).clear();
	await expect(ready).toBeEnabled();
	const plain = await image.getAttribute('src');
	await page
		.getByLabel('Файл значка QR-кода')
		.setInputFiles('../../crates/mw-qr/src/icons/telegram.png');
	await expect(radio('Свой значок')).toBeChecked();
	await expect(ready).toBeEnabled();
	await expect(image).not.toHaveAttribute('src', plain!);
	expect((await readLink(image)).href).toBe(link);
	const form = await save(name + ' форма');
	expect(form.values).toMatchObject({
		data: link,
		kind: 'qr',
		qr_icon: expect.stringMatching(/^png:iVBOR/)
	});

	await page.getByRole('tab', { name: 'Редактор' }).click();
	await expect(page.getByRole('button', { name: /^Слой 2 · NE555/ })).toBeVisible();
	await button('Пустая этикетка').click();
	await button('Заменить').click();
	await button('Добавить слой').click();
	await page.getByRole('menuitem', { name: 'Код', exact: true }).click();
	await page.getByRole('textbox', { name: 'Данные кода' }).fill(link);
	const x = page.getByRole('textbox', { name: 'X, мм', exact: true });
	const before = await x.inputValue();
	await radio('ВКонтакте').press('ArrowRight');
	await expect(radio('Telegram')).toBeChecked();
	await expect(x).toHaveValue(before);
	await expect(ready).toBeEnabled();
	const layer = await save(name + ' слой');
	expect(layer.values.layout).toMatchObject({
		layers: [{ code: 'qr', data: link, qr_icon: 'telegram' }]
	});
	await page.reload();
	await page.getByRole('tab', { name: 'Шаблоны' }).click();
	await page
		.locator('.lbl-line')
		.filter({ hasText: name + ' слой' })
		.getByRole('button', { name: 'Открыть' })
		.click();
	await expect(radio('Telegram')).toBeChecked();
	await expect(image).toBeVisible();
	await fits(page);
});

test('редактор микросхемы, сдвиг мышью и клавишами, сохранение шаблона и защита от печати ошибочного ввода', async ({
	page,
	request
}) => {
	await toggle(request);
	await emulator(request, 'Макеты');
	await page.goto('/labels');
	await choose(page, 'Термопринтер', 'Макеты');
	await page.getByRole('tab', { name: 'Редактор' }).click();
	const layer = page.getByRole('button', { name: /^Слой 2 · NE555/ });
	const send = page.getByRole('button', { name: 'В эмулятор', exact: true });
	await expect(send).toBeEnabled();
	await layer.click();
	// По ширине рабочей колонки бумага должна занимать её основную часть.
	const paper = page.getByRole('region', { name: 'Предпросмотр этикетки' }).getByRole('img');
	await expect(paper).toBeVisible();
	expect((await paper.boundingBox())!.width).toBeGreaterThan(440);
	const x = page.getByRole('textbox', { name: 'X, мм', exact: true });
	const position = () => x.inputValue().then((t) => Number(t.replace(',', '.')));
	const start = await position();
	await page.keyboard.press('ArrowLeft');
	expect(await position()).toBeCloseTo(start - 0.1);
	await page.keyboard.press('Shift+ArrowLeft');
	expect(await position()).toBeCloseTo(start - 1.1);
	const box = await layer.boundingBox();
	const px = box!.x + box!.width / 2;
	const py = box!.y + box!.height / 2;
	await page.mouse.move(px, py);
	await page.mouse.down();
	await page.mouse.move(px - 14, py, { steps: 4 });
	await page.mouse.up();
	expect(await position()).toBeLessThan(start - 1.1);
	await page.getByRole('button', { name: 'Отменить', exact: true }).click();
	expect(await position()).toBeCloseTo(start - 1.1);
	await expect(send).toBeEnabled();
	await shot(page, 'editor');
	// Для быстрой формы выбираем короткую ленту. Открытый макет остаётся на своём рулоне.
	await page.getByRole('tab', { name: 'Быстрая печать' }).click();
	await page.getByRole('combobox', { name: 'Термопринтер' }).click();
	await page.getByRole('option', { name: 'Только предпросмотр' }).click();
	const roll = page.getByRole('combobox', { name: 'Рулон для макета' });
	await roll.click();
	await page
		.getByRole('option', { name: /43 × 15/ })
		.first()
		.click();
	await expect(roll).toHaveText(/43 × 15/);
	await page.getByRole('tab', { name: 'Редактор' }).click();
	await expect(roll).toHaveText(/58 × 40/);
	expect(await position()).toBeCloseTo(start - 1.1);
	await choose(page, 'Термопринтер', 'Макеты');
	await x.fill('300');
	await expect(x).toHaveAttribute('aria-invalid', 'true');
	await expect(send).toBeDisabled();
	await expect(page.getByRole('button', { name: 'Сохранить шаблон', exact: true })).toBeDisabled();
	await x.fill('26');
	await x.blur();
	await expect(send).toBeEnabled();
	await page.getByRole('button', { name: 'Сохранить шаблон', exact: true }).click();
	const save = page.getByRole('dialog', { name: 'Сохранить шаблон' });
	await save.getByRole('textbox', { name: 'Название шаблона' }).fill('Радиодеталь DIP');
	await save.getByRole('button', { name: 'Сохранить', exact: true }).click();
	await expect(save).toBeHidden();
	await page.getByRole('tab', { name: 'Шаблоны' }).click();
	await expect(page.getByText('Радиодеталь DIP', { exact: true })).toBeVisible();
	await shot(page, 'templates');
	await page.setViewportSize({ width: 360, height: 780 });
	await page.getByRole('tab', { name: 'Редактор' }).click();
	await expect(send).toBeEnabled();
	await fits(page);
	await shot(page, 'editor-phone');
});

test.describe('перенос', () => {
	test.use({ hasTouch: true });
	test('книжный макет с PNG и недостающим слоем сохраняется по выбору, после загрузки открывается касанием', async ({
		request,
		page
	}) => {
		await toggle(request);
		await page.goto('/labels');
		await page.getByRole('tab', { name: 'Шаблоны' }).click();
		await page.getByRole('button', { name: 'Из Термопринта' }).click();
		const dialog = page.getByRole('dialog', { name: 'Перенос из Термопринта' });
		const src = 'a'.repeat(32) + '.png';
		const name = 'Таймер в сборе';
		const data = [
			{
				name,
				template: 'editor',
				profile: '43x15',
				values: {
					orientation: 'portrait',
					layout: {
						width: 15,
						height: 43,
						layers: [
							{ kind: 'image', x: 1, y: 3, w: 13, h: 10, src },
							{
								kind: 'text',
								x: 1,
								y: 16,
								w: 13,
								h: 8,
								runs: [{ text: 'NE555', size: 9, font: 'sans' }]
							},
							{ kind: 'image', x: 3, y: 30, w: 9, h: 6, src: 'b'.repeat(32) + '.png' }
						]
					}
				}
			}
		];
		const icons = await ok<{ id: string; png: string }[]>(
			await request.get(path + 'icons?query=soic8&offset=0&limit=3')
		);
		const buffer = Buffer.from(icons.find((i) => i.id === 'fx:soic8')!.png, 'base64');
		const { profiles } = await ok<LabelCatalog>(await request.get(path + 'catalog'));
		const roll = {
			...profiles.find((p) => p.id === '43x15')!,
			name: 'Рулон из мастерской',
			q_gap: 4
		};
		await dialog.getByLabel('Рулоны · settings.json').setInputFiles({
			name: 'settings.json',
			buffer: Buffer.from(JSON.stringify({ profiles: { '43x15': roll } })),
			mimeType: 'application/json'
		});
		await dialog.getByLabel('Шаблоны · presets.json').setInputFiles({
			name: 'presets.json',
			buffer: Buffer.from(JSON.stringify(data)),
			mimeType: 'application/json'
		});
		await dialog
			.getByLabel('Изображения из uploads')
			.setInputFiles({ name: src, mimeType: 'image/png', buffer });
		await dialog.getByRole('button', { name: 'Проверить файлы' }).click();
		await expect(dialog.getByText('Слой 3', { exact: true })).toBeVisible();
		const mark = dialog.getByRole('checkbox', { name });
		await expect(mark).toBeDisabled();
		await dialog.getByRole('button', { name: 'Убрать этот слой' }).click();
		await expect(mark).toBeEnabled();
		const preview = dialog.getByRole('region', { name: 'Предпросмотр этикетки' });
		await expect(preview.getByText(/177 × 508/)).toBeVisible();
		await expect(preview.getByText(/43 × 15 мм · зазор 4 мм/)).toBeVisible();
		await dialog.getByRole('button', { name: 'Смотреть' }).last().click();
		await expect(dialog.getByRole('heading', { name: roll.name })).toBeVisible();
		await expect(dialog.getByText(/Шаг подачи 19 мм/)).toBeVisible();
		const list = () =>
			request.get(path + 'templates').then((r) => ok<{ name: string; shared: boolean }[]>(r));
		expect((await list()).some((t) => t.name === name)).toBe(false);
		await mark.click();
		await dialog.getByRole('button', { name: 'Сохранить отмеченные (1)' }).click();
		await expect(dialog).toBeHidden();
		expect((await list()).find((t) => t.name === name)?.shared).toBe(true);
		await page.reload();
		await page.setViewportSize({ width: 375, height: 812 });
		await page.getByRole('tab', { name: 'Шаблоны' }).tap();
		await page.getByRole('searchbox', { name: 'Поиск шаблонов' }).fill(name);
		await page.getByRole('button', { name: 'Открыть', exact: true }).tap();
		const editor = page.getByRole('region', { name: 'Предпросмотр этикетки' });
		await expect(editor.getByText(/177 × 508/)).toBeVisible();
		await expect(editor.getByText(/43 × 15 мм · зазор 4 мм/)).toBeVisible();
		const pic = editor.getByRole('button', { name: /Слой 1 · / });
		await pic.tap();
		await expect(page.getByRole('heading', { name: /слой 1/i })).toBeVisible();
		await editor.getByRole('button', { name: /Слой 2 · NE555/ }).tap();
		await expect(page.getByRole('textbox', { name: 'Надпись' })).toHaveValue('NE555');
		await fits(page);
	});
});

test('типовой рулон из шаблонов сохраняет зазор и шаг независимо от принтера', async ({
	page,
	request
}) => {
	await toggle(request);
	await emulator(request, 'Размеры');
	const printer = async () =>
		(await ok<LabelPrinter[]>(await request.get(path + 'printers'))).find(
			(p) => p.name === 'Размеры'
		)!;
	const before = await printer();
	await page.goto('/labels');
	await choose(page, 'Термопринтер', 'Размеры');
	const text = page.getByRole('textbox', { name: 'Текст', exact: true });
	await text.fill('ATmega328P');
	const templates = page.getByRole('tab', { name: 'Шаблоны' });
	await templates.click();
	const sizes = page.getByRole('button', { name: 'Размеры этикеток' });
	await expect(sizes).toBeVisible();
	await sizes.click();
	const picker = page.getByRole('dialog', { name: 'Размер этикетки и зазор' });
	const search = picker.getByRole('searchbox', { name: 'Поиск размера' });
	await expect(picker).toBeVisible();
	await shot(page, 'sizes');
	await search.fill('43 х 25');
	await picker.getByRole('button', { name: '43 × 25 мм', exact: true }).click();
	const gap = picker.getByRole('textbox', { name: 'Зазор, мм' });
	await gap.fill('2,5');
	await expect(gap).toHaveAttribute('aria-invalid', 'true');
	const use = picker.getByRole('button', { name: 'Для быстрой печати' });
	await expect(use).toBeDisabled();
	await picker.getByRole('button', { name: '3 мм', exact: true }).click();
	await expect(gap).toHaveValue('3');
	await expect(picker.getByText('Шаг подачи 28 мм', { exact: true })).toBeVisible();
	await use.click();
	await expect(picker).toBeHidden();
	await expect(text).toHaveValue('ATmega328P');
	await expect(page.getByRole('combobox', { name: 'Термопринтер' })).toHaveText(
		/Только предпросмотр/
	);
	const stage = page.getByRole('region', { name: 'Предпросмотр этикетки' });
	await expect(stage.getByText(/43 × 25 мм · зазор 3 мм/)).toBeVisible();
	await expect(stage.getByRole('img')).toBeVisible();
	await page.getByRole('button', { name: 'Сохранить шаблон', exact: true }).click();
	const save = page.getByRole('dialog', { name: 'Сохранить шаблон' });
	const name = 'Кассета 43 × 25';
	await save.getByRole('textbox', { name: 'Название шаблона' }).fill(name);
	await save.getByRole('button', { name: 'Сохранить', exact: true }).click();
	await expect(save).toBeHidden();
	const saved = (await ok<LabelTemplate[]>(await request.get(path + 'templates'))).find(
		(t) => t.name === name
	)!;
	expect(saved.profile).toMatchObject({
		width_mm: 43,
		height_mm: 25,
		q_length: 25,
		q_gap: 3,
		window_mm: 43
	});
	await page.reload();
	await templates.click();
	const card = page.locator('.lbl-line').filter({ hasText: name });
	await expect(card).toContainText('43 × 25 мм · зазор 3 мм');
	await card.getByText(name, { exact: true }).click({ button: 'right' });
	await page.getByRole('menuitem', { name: 'Переименовать…' }).click();
	const rename = page.getByRole('dialog', { name: 'Сохранить изменения' });
	await expect(rename.getByRole('textbox', { name: 'Название шаблона' })).toHaveValue(name);
	await rename.getByRole('button', { name: 'Отмена' }).click();
	await expect(rename).toBeHidden();
	await card.getByRole('button', { name: 'Открыть' }).click();
	await expect(stage.getByText(/43 × 25 мм · зазор 3 мм/)).toBeVisible();
	await expect(text).toHaveValue('ATmega328P');
	expect(await printer()).toMatchObject({
		profile: before.profile,
		version: before.version,
		pending: before.pending
	});
	await page.setViewportSize({ width: 360, height: 780 });
	await templates.click();
	await sizes.click();
	await search.fill('100x150');
	await picker.getByRole('button', { name: '100 × 150 мм', exact: true }).click();
	await expect(picker.getByText('Шаг подачи 153 мм', { exact: true })).toBeVisible();
	expect(await picker.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await fits(page);
	await shot(page, 'sizes-phone');
	await picker.getByRole('button', { name: 'Пустой макет' }).click();
	await expect(page.getByRole('tab', { name: 'Редактор' })).toHaveAttribute(
		'aria-selected',
		'true'
	);
	await expect(stage.getByText(/100 × 150 мм · зазор 3 мм/)).toBeVisible();
	await fits(page);

	// Правка только зазора тоже меняет сохранённый шаблон. Защита нужна и из соседней вкладки.
	await page.setViewportSize({ width: 1440, height: 900 });
	await page.getByRole('tab', { name: 'Быстрая печать' }).click();
	await expect(stage.getByText(/43 × 25 мм · зазор 3 мм/)).toBeVisible();
	await sizes.click();
	await picker.getByRole('button', { name: '2 мм', exact: true }).click();
	await picker.getByRole('button', { name: 'Выбрать размер' }).click();
	await expect(stage.getByText(/43 × 25 мм · зазор 2 мм/)).toBeVisible();
	await templates.click();
	await page.getByRole('link', { name: /^Заказы/ }).click();
	const leave = page.getByRole('alertdialog', { name: 'Уйти без сохранения?' });
	await expect(leave).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(leave).toBeHidden();
	await page.getByRole('tab', { name: 'Быстрая печать' }).click();
	await page.getByRole('button', { name: 'Сохранить шаблон', exact: true }).click();
	const edit = page.getByRole('dialog', { name: 'Сохранить изменения' });
	await edit.getByRole('button', { name: 'Обновить шаблон' }).click();
	await expect(edit).toBeHidden();
	const updated = (await ok<LabelTemplate[]>(await request.get(path + 'templates'))).find(
		(t) => t.name === name
	)!;
	expect(updated.profile).toMatchObject({ width_mm: 43, height_mm: 25, q_length: 25, q_gap: 2 });
	expect(updated.version).toBe(saved.version + 1);

	// Переименование из меню библиотеки не заменяет текст в открытой форме.
	await text.fill('ATmega16');
	await templates.click();
	await card.getByText(name, { exact: true }).click({ button: 'right' });
	await page.getByRole('menuitem', { name: 'Переименовать…' }).click();
	const renamed = name + ' новая';
	await rename.getByRole('textbox', { name: 'Название шаблона' }).fill(renamed);
	await rename.getByRole('button', { name: 'Обновить шаблон' }).click();
	await expect(card.getByText(renamed, { exact: true })).toBeVisible();
	await page.getByRole('tab', { name: 'Быстрая печать' }).click();
	await expect(text).toHaveValue('ATmega16');
	await page.getByRole('button', { name: 'Сохранить шаблон', exact: true }).click();
	await expect(edit.getByRole('textbox', { name: 'Название шаблона' })).toHaveValue(renamed);
	await edit.getByRole('button', { name: 'Обновить шаблон' }).click();
	await expect(edit).toBeHidden();
	const latest = (await ok<LabelTemplate[]>(await request.get(path + 'templates'))).find(
		(t) => t.id === saved.id
	)!;
	expect(latest).toMatchObject({ name: renamed, version: updated.version + 2 });
	expect(latest.spec.values.text).toBe('ATmega16');

	// Чужую редакцию нельзя подставить вместо черновика без подтверждения.
	await text.fill('ATmega32');
	const { id, version, shared, spec, profile } = latest;
	await ok<LabelTemplate>(
		await request.post(path + 'templates', {
			data: { id, version, shared, spec, profile, name: renamed + ' 2' }
		})
	);
	await page.getByRole('button', { name: 'Сохранить шаблон', exact: true }).click();
	await edit.getByRole('button', { name: 'Обновить шаблон' }).click();
	await edit.getByRole('button', { name: 'Открыть актуальный вариант' }).click();
	const replace = page.getByRole('alertdialog', { name: 'Заменить этикетку?' });
	await replace.getByRole('button', { name: 'Отмена' }).click();
	await expect(text).toHaveValue('ATmega32');
});
