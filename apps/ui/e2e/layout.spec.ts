import { expect, test, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import type { Client } from '$api/Client';
import type { ServerInfo } from '$api/ServerInfo';
import {
	createClient,
	createOrder,
	patchOrder,
	sessionToken,
	statusId,
	uniqPhone
} from './support/api';
import type { ScreenCase } from './support/layout';
import {
	banner,
	bottomNav,
	createLayoutPoint,
	layoutCases,
	layoutPoint,
	oncePerWorker,
	prepareLayout,
	scene,
	type IdleRevision
} from './support/layout-scenes';
import { mod, orderPanel, submitLogin } from './support/ui';

/**
 * The data of the scenes: a list longer than any window, an order with every field, one to issue. The
 * orders are at a point of their own, chosen on the device: the list shows only them (not other tests'
 * orders), and the top bar carries the point's button with a long name.
 */
interface Seed {
	marker: string;
	point: number;
	full: number;
	ready: number;
	client: Client;
}

// Fictional people of different name lengths.
const NAMES = [
	'Константинопольская Анастасия Владимировна',
	'Ли Ан',
	'Тестов Пётр Сергеевич',
	'Обходчикова-Широкова Екатерина',
	'Семёнов Аркадий',
	'Примерова Ольга Ивановна',
	'Длинноименный Вячеслав Александрович',
	'Ким Юна'
];
const DEVICES = [
	['Смартфон', 'Samsung', 'Galaxy A54'],
	['Ноутбук', 'Lenovo', 'IdeaPad 5 Pro 16ACH6'],
	['Планшет', 'Apple', 'iPad Air'],
	['Телевизор', 'LG', 'OLED55C3RLA'],
	['Смарт-часы', 'Huawei', 'Watch GT 4'],
	['Игровая приставка', 'Sony', 'PlayStation 5']
] as const;
const MALFUNCTIONS = [
	'Не включается',
	'Разбит экран, после падения не реагирует на касания в нижней части',
	'Не заряжается',
	'Сильно греется под нагрузкой и выключается через десять минут работы',
	'Нет звука'
];

async function inBatches<T>(n: number, make: (i: number) => Promise<T>): Promise<T[]> {
	const out: T[] = [];
	for (let i = 0; i < n; i += 8) {
		const batch = Array.from({ length: Math.min(8, n - i) }, (_, k) => make(i + k));
		out.push(...(await Promise.all(batch)));
	}
	return out;
}

async function makeSeed(request: APIRequestContext): Promise<Seed> {
	const { marker, point } = await layoutPoint(request);
	const ready = await statusId(request, 'Готов');
	const clients = await inBatches(NAMES.length, (i) =>
		createClient(request, { full_name: NAMES[i]!, phones: [{ phone: uniqPhone(), note: '' }] })
	);
	// 40 in work (the list by default) and 6 ready.
	await inBatches(46, (i) => {
		const [device_type, brand, model] = DEVICES[i % DEVICES.length]!;
		return createOrder(request, {
			client: { existing: clients[i % clients.length]!.id },
			service_point_id: point,
			device_type,
			brand,
			model: `${model} ${marker}`,
			malfunction: MALFUNCTIONS[i % MALFUNCTIONS.length]!,
			prepayment: i % 3 === 0 ? 150000 : 0,
			estimate_from: i % 4 === 0 ? 450000 : null,
			need_call: i % 5 === 0,
			need_parts: i % 7 === 0,
			status_id: i >= 40 ? ready : null
		});
	});
	const client = clients[0]!;
	const issuable = await createOrder(request, {
		client: { existing: client.id },
		service_point_id: point,
		device_type: 'Смартфон',
		brand: 'Xiaomi',
		model: `Redmi Note 13 Pro ${marker}`,
		malfunction: 'Не работает кнопка питания',
		status_id: ready,
		estimate_from: 405000,
		prepayment: 50000
	});
	const full = await createOrder(request, {
		client: { existing: client.id },
		service_point_id: point,
		device_type: 'Ноутбук',
		brand: 'ASUS',
		model: `ROG Strix G16 G614JV ${marker}`,
		serial: 'SN-TEST-0000-1234-5678',
		color: 'Серый металлик',
		device_password: '1234',
		completeness: 'Зарядное устройство, сумка, мышь',
		device_condition: 'Потёртости на крышке, скол на углу',
		malfunction:
			'После обновления BIOS не включается, индикатор питания мигает оранжевым, вентиляторы не крутятся',
		internal_comment: 'Клиент просит позвонить перед заменой материнской платы',
		master: 'Тестов',
		estimate_from: 1200000,
		estimate_to: 1850000,
		prepayment: 300000,
		warranty: '90 дней',
		need_call: true,
		need_parts: true
	});
	await patchOrder(request, full.id, {
		work_done: 'Диагностика, прошивка BIOS программатором, чистка системы охлаждения'
	});
	return { marker, point, full: full.id, ready: issuable.id, client };
}

const seedOnce = oncePerWorker(makeSeed);

/** The innermost block that holds all the given controls: a row of controls without a role of its own. */
const rowWith = (page: Page, ...controls: Locator[]) =>
	controls.reduce((row, has) => row.filter({ has }), page.getByRole('main').locator('div')).last();
// Panels and dialogs: their header and footer have no role, so their own classes find them.
const panelBars = (panel: Locator) => [
	panel.locator(':scope > .head'),
	panel.locator(':scope > .foot')
];
const dialogBars = (dialog: Locator) => [
	dialog.locator(':scope > .mw-dialog-head'),
	dialog.locator(':scope > .mw-dialog-foot')
];
const orderRow = (page: Page, id: number) =>
	page
		.getByRole('grid', { name: 'Заказы' })
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
/** A phone shows the list as cards: buttons named by the number. */
const orderCard = (page: Page, id: number) =>
	page.getByRole('main').getByRole('button', { name: new RegExp(`^№ ${id}(?!\\d)`) });

async function openOrderPanel(page: Page, c: ScreenCase, seed: Seed, id: number) {
	await page.goto(`/orders?q=${encodeURIComponent(seed.marker)}&chips=all`);
	if (c.phone) await orderCard(page, id).click();
	else await orderRow(page, id).getByRole('gridcell').nth(3).click();
	await expect(orderPanel(page, id).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	return orderPanel(page, id);
}

/** The intake sheet just opened: the client found by the phone and chosen, then the sheet closed. */
async function intakeScene(page: Page, c: ScreenCase, seed: Seed, idleRevision: IdleRevision) {
	const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
	await expect(sheet.getByRole('combobox', { name: 'Телефон', exact: true })).toBeFocused();
	await page.keyboard.type(seed.client.phones[0]!.phone);
	await page.getByRole('option').filter({ hasText: seed.client.full_name }).click();
	await expect(sheet.getByRole('region', { name: 'Клиент заказа' })).toContainText(
		seed.client.full_name
	);
	await scene(page, c, 'intake', dialogBars(sheet), idleRevision);
	await page.keyboard.press('Escape');
	await expect(sheet).toBeHidden();
}

/**
 * The first run, outside the shell: the server's answer says the base is new (nothing is sent), the choice
 * and the form of an empty base. Last of the scenes: the answer is put back after it.
 */
async function setupScenes(page: Page, c: ScreenCase, idleRevision: IdleRevision) {
	const info = '**/api/v1/server-info';
	await page.route(info, async (route) => {
		const response = await route.fetch();
		const body = (await response.json()) as ServerInfo;
		await route.fulfill({ response, json: { ...body, setup_required: true } });
	});
	await page.goto('/setup');
	await expect(page.getByRole('heading', { name: 'Первый запуск' })).toBeVisible();
	await scene(page, c, 'setup', [], idleRevision);
	await page.getByRole('button', { name: 'Начать с пустой базы' }).click();
	await expect(page.getByRole('textbox', { name: /^Название сервиса/ })).toBeVisible();
	await page.getByRole('textbox', { name: 'Мастера' }).fill('Константинопольский Вячеслав');
	await page.getByRole('textbox', { name: 'Мастера' }).press('Enter');
	await scene(page, c, 'setup-form', [], idleRevision);
	await page.unroute(info);
}

/** A phone after the list and the panel: «Настройки» (the list, then «Внешний вид») and the intake. */
async function phoneScenes(page: Page, c: ScreenCase, seed: Seed, idleRevision: IdleRevision) {
	await page.goto('/settings');
	const sections = page.getByRole('navigation', { name: 'Разделы настроек' });
	await expect(sections.getByRole('link', { name: 'Внешний вид' })).toBeVisible();
	await scene(page, c, 'settings', [banner(page), bottomNav(page)], idleRevision);

	await sections.getByRole('link', { name: 'Внешний вид' }).click();
	await expect(page.getByRole('heading', { name: 'Внешний вид' })).toBeVisible();
	await scene(page, c, 'appearance', [banner(page), bottomNav(page)], idleRevision);

	// Intake from «Принять» of the bottom navigation.
	await page.goto('/orders');
	await expect(orderCard(page, seed.full)).toBeAttached();
	await bottomNav(page)
		.getByRole('button', { name: /Принять/ })
		.click();
	await intakeScene(page, c, seed, idleRevision);

	await setupScenes(page, c, idleRevision);
}

/** The thumb of a switch sits in the middle of its track: the same gap above, below and on the side. */
async function expectThumbCentred(page: Page, label: string) {
	const sw = page.getByRole('switch', { name: label });
	await expect(sw).toBeEnabled();
	for (const checked of [false, true]) {
		// The state of the input only, without an event: the setting on the server stays as it is.
		await sw.evaluate((el, on) => ((el as HTMLInputElement).checked = on), checked);
		const g = await sw.evaluate(async (el) => {
			// The thumb slides: measure it where it stops.
			await Promise.all(el.parentElement!.getAnimations({ subtree: true }).map((a) => a.finished));
			const track = el.parentElement!.querySelector('.track')!.getBoundingClientRect();
			const thumb = el.parentElement!.querySelector('.thumb')!.getBoundingClientRect();
			return {
				top: thumb.top - track.top,
				bottom: track.bottom - thumb.bottom,
				left: thumb.left - track.left,
				right: track.right - thumb.right
			};
		});
		const on = checked ? 'on' : 'off';
		expect(
			Math.abs(g.top - g.bottom),
			`${on}: above and below ${JSON.stringify(g)}`
		).toBeLessThanOrEqual(0.5);
		const side = checked ? g.right : g.left;
		expect(
			Math.abs(side - g.top),
			`${on}: side and above ${JSON.stringify(g)}`
		).toBeLessThanOrEqual(0.5);
	}
}

for (const scale of [1, 1.25]) {
	test(`the thumb of a switch is centred in its track at ${scale}`, async ({ page }) => {
		await page.addInitScript(
			(v) => localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: v })),
			scale
		);
		await page.goto('/settings/orders');
		await expectThumbCentred(page, 'Проверять обязательные поля при приёме');
	});
}

test.describe('a touch screen', () => {
	test.use({ hasTouch: true, isMobile: true });
	test('the thumb of a switch is centred in its track', async ({ page }) => {
		await page.goto('/settings/orders');
		await expectThumbCentred(page, 'Проверять обязательные поля при приёме');
	});
});

/** The search of the top bar: in the middle of the window when there is room, never over its neighbours. */
async function expectSearchPlace(page: Page, c: ScreenCase) {
	const r = await page.getByRole('banner').evaluate((bar) => {
		const rect = (el: Element | null) => el!.getBoundingClientRect();
		const search = rect(bar.querySelector('.find'));
		const title = rect(bar.querySelector('.title'));
		const actions = rect(bar.querySelector('.actions'));
		return {
			centre: (search.left + search.right) / 2,
			window: window.innerWidth / 2,
			overTitle: search.left < title.right - 0.5,
			overActions: search.right > actions.left + 0.5
		};
	});
	expect(r.overTitle, 'the search runs over the title').toBe(false);
	expect(r.overActions, 'the search runs over the actions').toBe(false);
	if (['md', 'lg', 'xl'].includes(c.band))
		expect(
			Math.abs(r.centre - r.window),
			'the search is in the middle of the window'
		).toBeLessThanOrEqual(1);
}

layoutCases((c) => {
	test('scenes', async ({ page, request }) => {
		test.setTimeout(90_000);
		const seed = await seedOnce(request);
		const idleRevision = await prepareLayout(page, c, seed.point);
		const grid = page.getByRole('grid', { name: 'Заказы' });
		const filter = page.getByRole('searchbox', { name: 'Фильтр списка' });
		const listBars = () => [
			banner(page),
			page.getByRole('group', { name: 'Быстрые фильтры' }),
			rowWith(page, filter, page.getByRole('button', { name: 'Фильтры', exact: true })),
			...(c.phone ? [bottomNav(page)] : [])
		];

		// «Заказы»: the whole list, more rows than fit (on a phone, cards).
		await page.goto('/orders');
		if (c.phone)
			await expect(
				page.getByRole('main').getByRole('button', { name: /^№ \d/ }).nth(5)
			).toBeVisible();
		else await expect(grid.getByRole('row').nth(12)).toBeVisible();
		await scene(page, c, 'orders', listBars(), idleRevision);
		await expectSearchPlace(page, c);
		// A finger cannot hover: the card's whole title is on the screen, not only in its hint.
		if (c.touch) {
			const title = page.getByRole('main').locator('.card .title').first();
			await expect(title).toBeVisible();
			const cut = await title.evaluate((el) => el.scrollWidth > el.clientWidth + 1);
			expect(cut, 'the title of the card is cut on a touch screen').toBe(false);
			// Nor has it keys: no shortcut hints (the top bar's search shows its whole label).
			await expect(page.locator('kbd:visible')).toHaveCount(0);
		}

		// The order panel over the list (on a phone, the whole screen).
		const panel = await openOrderPanel(page, c, seed, seed.full);
		await scene(
			page,
			c,
			'panel',
			[...(c.phone ? [] : [banner(page)]), ...panelBars(panel)],
			idleRevision
		);

		if (c.phone) {
			await phoneScenes(page, c, seed, idleRevision);
			return;
		}

		// The full card.
		await page.goto(`/orders/${seed.full}`);
		const card = page.getByRole('main');
		await expect(card.getByRole('heading', { name: `№ ${seed.full}`, level: 1 })).toBeVisible();
		await expect(card.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
		await scene(
			page,
			c,
			'card',
			[
				banner(page),
				card
					.locator('div')
					.filter({ has: page.getByRole('heading', { level: 1 }) })
					.last()
			],
			idleRevision
		);

		// Intake (N) with the client found by the phone and chosen.
		await page.goto('/orders');
		await expect(grid).toBeVisible();
		await page.keyboard.press('n');
		await intakeScene(page, c, seed, idleRevision);

		// «Клиенты» with the client's panel.
		await page.goto(`/clients?client=${seed.client.id}`);
		const clientPanel = page.getByRole('dialog', { name: seed.client.full_name });
		await expect(clientPanel.getByRole('textbox', { name: 'ФИО' })).toHaveValue(
			seed.client.full_name
		);
		await scene(
			page,
			c,
			'clients',
			[
				banner(page),
				...panelBars(clientPanel),
				rowWith(page, filter, page.getByRole('group', { name: 'Быстрые фильтры' }))
			],
			idleRevision
		);

		// «Выдать» over the panel of a ready order.
		const readyPanel = await openOrderPanel(page, c, seed, seed.ready);
		await readyPanel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${seed.ready}` });
		await expect(issue.getByRole('textbox', { name: /^Базовая цена/ })).toBeVisible();
		await scene(page, c, 'issue', dialogBars(issue), idleRevision);
		await page.keyboard.press('Escape');
		await expect(issue).toBeHidden();

		// Ctrl F with the orders found.
		await page.goto('/orders');
		await expect(grid).toBeVisible();
		await page.keyboard.press(`${await mod(page)}+KeyF`);
		const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
		await palette.getByRole('combobox').fill(seed.marker);
		await expect(palette.getByRole('option').nth(3)).toBeVisible();
		await scene(page, c, 'palette', [], idleRevision);
		await page.keyboard.press('Escape');

		await setupScenes(page, c, idleRevision);
	});

	test.describe('signed in', () => {
		// The server of 4174 has an administrator: it asks to sign in, and the top bar then carries the
		// user's menu as well as the point (the widest top bar there is).
		test.use({ baseURL: 'http://127.0.0.1:4174' });

		test('login and the top bar', async ({ page, request }) => {
			const idleRevision = await prepareLayout(page, c);
			await page.goto('/login');
			await expect(page.getByRole('button', { name: 'Войти' })).toBeVisible();
			if (c.name === '720p' || c.name === '4k' || c.phone)
				await scene(page, c, 'login', [], idleRevision);

			await submitLogin(page);
			// Signed in: the user's menu in the top bar; a phone keeps it in «Ещё».
			if (c.phone) await expect(bottomNav(page)).toBeVisible();
			else await expect(page.getByRole('button', { name: /Администратор/ })).toBeVisible();
			const token = await sessionToken(page);
			const { point } = await createLayoutPoint(request, token);
			await page.evaluate((id) => localStorage.setItem('mw.point', String(id)), point);
			await page.goto('/orders');
			// A phone keeps the point and the user's menu in «Ещё»: its top bar is the same signed in.
			if (c.phone) {
				await expect(bottomNav(page).getByRole('button', { name: /Ещё/ })).toBeVisible();
			} else {
				await expect(page.getByRole('grid', { name: 'Заказы' })).toBeVisible();
				await expect(page.getByRole('button', { name: /^Точка/ })).toBeVisible();
			}
			await scene(
				page,
				c,
				'signed-in',
				[
					banner(page),
					page.getByRole('group', { name: 'Быстрые фильтры' }),
					rowWith(
						page,
						page.getByRole('searchbox', { name: 'Фильтр списка' }),
						page.getByRole('button', { name: 'Фильтры', exact: true })
					),
					...(c.phone ? [bottomNav(page)] : [])
				],
				idleRevision
			);
		});
	});
});
