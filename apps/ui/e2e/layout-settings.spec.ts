import { expect, test, type Locator, type Page } from '@playwright/test';
import type { ImportReportView } from '$api/ImportReportView';
import type { LegacyImportItem } from '$api/LegacyImportItem';
import type { ScreenCase } from './support/layout';
import {
	banner,
	bottomNav,
	layoutCases,
	layoutPoint,
	oncePerWorker,
	prepareLayout,
	scene,
	type IdleRevision
} from './support/layout-scenes';

const settingsPoint = oncePerWorker(async (request) => {
	const { marker, point } = await layoutPoint(request);
	// A long name in the rows of «Статусы» and «Справочники»: archived at once, so no picker of another
	// spec shows it, while the archive of the screen does.
	const status = await request.post('/api/v1/statuses', {
		data: {
			name: `Согласование стоимости ремонта с клиентом по телефону, ${marker}`,
			kind: 'diagnostics',
			color: 'violet'
		}
	});
	expect(status.ok(), await status.text()).toBe(true);
	const statusIdOf = ((await status.json()) as { id: number }).id;
	await request.patch(`/api/v1/statuses/${statusIdOf}`, { data: { archived: true } });
	const value = await request.post('/api/v1/dictionaries/device_type', {
		data: { value: `Многофункциональное устройство печати и сканирования ${marker}` }
	});
	expect(value.ok(), await value.text()).toBe(true);
	const valueId = ((await value.json()) as { id: number }).id;
	await request.patch(`/api/v1/dictionary-items/${valueId}`, { data: { archived: true } });
	return point;
});

// The server of the sweep is set up and has no import (an import there could only replace its data): the
// past imports and a report are answers made up here, with long paths and many numbers.
const LONG_PATH =
	'C:\\Users\\Администратор\\Documents\\Сервисный центр «Галерея»\\MyWork2 (копия от 01.11.2026)';
const SAMPLE_IMPORTS: LegacyImportItem[] = [
	{
		id: 9002,
		imported_at: '2026-11-19T14:05:09',
		source_path: LONG_PATH,
		mode: 'replace',
		orders: 10482,
		warnings: 314
	},
	{
		id: 9001,
		imported_at: '2026-11-18T09:30:00',
		source_path: 'D:\\MyWork2',
		mode: 'into_empty',
		orders: 10479,
		warnings: 0
	}
];
const ids = (from: number, n: number) => Array.from({ length: n }, (_, i) => from + i * 7);
const LONG_NOTE =
	'Клиента с таким номером нет в ClientsMap, он восстановлен из полей заказа — длинное пояснение, которое должно переноситься по словам и не раздвигать строку';
const SAMPLE_REPORT: ImportReportView = {
	id: 9002,
	imported_at: '2026-11-19T14:05:09',
	source_path: LONG_PATH,
	mode: 'replace',
	orders: 10482,
	clients: 6311,
	users: 4,
	stock_items: 0,
	files: { copied: 3214, bytes: 1_932_735_283, missing: 12 },
	groups: [
		{
			code: 'date_unparsed',
			severity: 'warning',
			title: 'Не разобрана дата',
			count: 390,
			order_ids: ids(10001, 150),
			entries: [
				{
					source: 'HistoryBD',
					key: '88412',
					field: 'DATA',
					value: '31-02-2016 25:61',
					message: 'Дата записи не разобрана: взята дата приёма заказа или время импорта.'
				},
				{ source: 'StatesMap', key: '9021', field: 'date', value: 'вчера', message: '' }
			],
			entries_count: 240
		},
		{
			code: 'barcode_duplicate',
			severity: 'warning',
			title: 'Одинаковый штрихкод у нескольких заказов',
			count: 277,
			order_ids: ids(10003, 40),
			entries: [],
			entries_count: 0
		},
		{
			code: 'client_missing',
			severity: 'warning',
			title: 'Клиент не найден — восстановлен из заказа',
			count: 3,
			order_ids: [],
			entries: [
				{
					source: 'Catalog',
					key: '10005',
					field: 'ClientId',
					value: '4021',
					message: LONG_NOTE
				},
				{ source: 'Catalog', key: '10012', field: 'ClientId', value: '4033', message: '' }
			],
			entries_count: 3
		},
		{
			code: 'phone_split',
			severity: 'info',
			title: 'Телефоны разложены по номерам',
			count: 812,
			order_ids: ids(10010, 12),
			entries: [],
			entries_count: 0
		},
		{
			code: 'status_custom',
			severity: 'info',
			title: 'Добавлен статус из старой базы',
			count: 2,
			order_ids: [],
			entries: [
				{
					source: 'Catalog',
					key: 'Согласование с клиентом',
					field: 'Status_remonta',
					value: 'Согласование с клиентом',
					message: ''
				}
			],
			entries_count: 2
		}
	],
	warnings_text: 'Отчёт',
	files_pending: true
};

/** «Импорт из MyWork 2»: the past imports, then the report of one with its first group open. */
async function importScenes(
	page: Page,
	c: ScreenCase,
	bars: Locator[],
	idleRevision: IdleRevision
) {
	await page.route('**/api/v1/legacy-imports', (route) => route.fulfill({ json: SAMPLE_IMPORTS }));
	await page.route('**/api/v1/legacy-imports/9002', (route) =>
		route.fulfill({ json: SAMPLE_REPORT })
	);
	await page.goto('/settings/import');
	await expect(page.getByRole('heading', { name: 'Импорт из MyWork 2' })).toBeVisible();
	await expect(page.getByRole('list', { name: 'Прошлые импорты' })).toBeVisible();
	await expect(page.getByRole('button', { name: 'Перенести снова' })).toBeVisible();
	await scene(page, c, 'settings-import', bars, idleRevision);

	await page.goto('/settings/import/9002');
	await expect(page.getByRole('heading', { name: 'Отчёт о переносе' })).toBeVisible();
	await page.getByRole('button', { name: /^Не разобрана дата/ }).click();
	await expect(page.getByRole('button', { name: /^Показать все/ })).toBeVisible();
	await expect(page.getByRole('list', { name: 'Записи: Не разобрана дата' })).toBeVisible();
	await expect(page.getByText('Показаны первые 2 из 240', { exact: false })).toBeVisible();
	await page.getByRole('button', { name: /^Клиент не найден/ }).click();
	await expect(
		page.getByRole('list', { name: 'Записи: Клиент не найден — восстановлен из заказа' })
	).toBeVisible();
	await scene(page, c, 'import-report', bars, idleRevision);
	await page.unroute('**/api/v1/legacy-imports');
	await page.unroute('**/api/v1/legacy-imports/9002');
}

/**
 * The rows of statuses, points and dictionaries, and the row of their column titles: nothing in a row runs
 * over its neighbour or out of the row. The form of a new status is a row of the same columns.
 */
const catalogRows = (page: Page) => [
	page.getByRole('main').getByRole('listitem'),
	page.getByRole('main').locator('.catalog-head')
];

/** «Пользователи»: long names and logins, no sign-in, no password, a disabled one; then the edit dialog. */
async function usersScenes(page: Page, c: ScreenCase, bars: Locator[], idleRevision: IdleRevision) {
	const long = 'Константинопольский-Вячеславович '.repeat(3).trim();
	const user = (id: number, over: Record<string, unknown>) => ({
		id,
		login: `login${id}`,
		display_name: `Пользователь ${id}`,
		role_id: 1,
		active: true,
		can_sign_in: true,
		is_master: false,
		has_password: true,
		created_at: '2026-01-01T00:00:00',
		version: 1,
		...over
	});
	const users = [
		user(1, { display_name: long, login: long.replace(/ /g, ''), is_master: true }),
		user(2, { login: '', can_sign_in: false, is_master: true, has_password: false }),
		user(3, { has_password: false }),
		user(4, { active: false })
	];
	const roles = [{ id: 1, name: long, permissions: [], version: 1 }];
	await page.route('**/api/v1/users', (route) => route.fulfill({ json: users }));
	await page.route('**/api/v1/roles', (route) => route.fulfill({ json: roles }));
	await page.goto('/settings/users');
	await expect(page.getByRole('heading', { name: 'Пользователи' })).toBeVisible();
	await expect(page.getByRole('list', { name: 'Отключённые' })).toBeVisible();
	await scene(
		page,
		c,
		'users',
		[...bars, page.getByRole('main').getByRole('listitem')],
		idleRevision
	);
	await page.getByRole('button', { name: 'Изменить: Пользователь 3' }).click();
	const dialog = page.getByRole('dialog', { name: 'Пользователь' });
	await expect(dialog.getByText('Пароля нет', { exact: false })).toBeVisible();
	await scene(page, c, 'users-edit', [], idleRevision);
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await page.unroute('**/api/v1/users');
	await page.unroute('**/api/v1/roles');
}

/** «Роли»: a long name, no users, many users, the rights in groups with their hints; then the edit dialog. */
async function rolesScenes(page: Page, c: ScreenCase, bars: Locator[], idleRevision: IdleRevision) {
	const long = 'Константинопольский-Вячеславович '.repeat(3).trim();
	const roles = [
		{ id: 1, name: long, permissions: ['orders_edit', 'users_manage'], version: 1 },
		{ id: 2, name: 'Мастер', permissions: ['orders_edit'], version: 1 },
		{ id: 3, name: 'Пустая', permissions: [], version: 1 }
	];
	const users = [1, 2, 3].map((id) => ({ id, role_id: id === 3 ? 1 : 2 }));
	await page.route('**/api/v1/users', (route) => route.fulfill({ json: users }));
	await page.route('**/api/v1/roles', (route) => route.fulfill({ json: roles }));
	await page.goto('/settings/roles');
	await expect(page.getByRole('heading', { name: 'Роли' })).toBeVisible();
	await expect(page.getByRole('list', { name: 'Роли' })).toBeVisible();
	await scene(
		page,
		c,
		'roles',
		[...bars, page.getByRole('main').getByRole('listitem')],
		idleRevision
	);
	await page.getByRole('button', { name: 'Изменить: Мастер' }).click();
	const dialog = page.getByRole('dialog', { name: 'Роль', exact: true });
	await expect(dialog.getByRole('checkbox', { name: 'Изменение заказов' })).toBeChecked();
	await scene(page, c, 'roles-edit', [], idleRevision);
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await page.unroute('**/api/v1/users');
	await page.unroute('**/api/v1/roles');
}

/** «Настройки → Общие», «Заказы» and «О программе»: each once its fields are filled from the server. */
async function serverSettingsScenes(
	page: Page,
	c: ScreenCase,
	bars: Locator[],
	idleRevision: IdleRevision
) {
	await page.goto('/settings/general');
	await expect(page.getByRole('heading', { name: 'Общие' })).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Следующий номер заказа' })).toHaveValue(/^\d+$/);
	await scene(page, c, 'general', bars, idleRevision);

	await page.goto('/settings/orders');
	await expect(page.getByRole('heading', { name: 'Заказы' })).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Долгая диагностика, дней' })).toHaveValue(
		/^\d+$/
	);
	await scene(page, c, 'orders-settings', bars, idleRevision);

	await page.goto('/settings/documents');
	await page.getByRole('button', { name: 'Условия приёма', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Документы и реквизиты' })).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Условия приёма', exact: true })).toBeEnabled();
	await scene(page, c, 'documents-settings', bars, idleRevision);

	await page.goto('/settings/print');
	await expect(page.getByRole('heading', { name: 'Печать', exact: true })).toBeVisible();
	await expect(page.getByRole('radiogroup', { name: 'Размер наклейки' })).toBeVisible();
	await scene(page, c, 'print-settings', bars, idleRevision);

	await page.goto('/settings/dictionaries?kind=device_type');
	await expect(page.getByRole('heading', { name: 'Справочники' })).toBeVisible();
	// Loaded: the values with their counts (the archived one of the seed is there).
	await expect(page.getByRole('main').getByRole('listitem').first()).toBeVisible();
	await scene(page, c, 'dictionaries', [...bars, ...catalogRows(page)], idleRevision);

	await page.goto('/settings/statuses');
	await expect(page.getByRole('heading', { name: 'Статусы' })).toBeVisible();
	await expect(page.getByRole('main').getByRole('listitem').first()).toBeVisible();
	await scene(
		page,
		c,
		'statuses',
		[...bars, ...catalogRows(page), page.getByRole('main').locator('.catalog-add')],
		idleRevision
	);

	await page.goto('/settings/points');
	await expect(page.getByRole('heading', { name: 'Точки' })).toBeVisible();
	await expect(page.getByRole('main').getByRole('listitem').first()).toBeVisible();
	await scene(page, c, 'points', [...bars, ...catalogRows(page)], idleRevision);

	await usersScenes(page, c, bars, idleRevision);
	await rolesScenes(page, c, bars, idleRevision);

	await page.goto('/settings/about');
	await expect(page.getByRole('heading', { name: 'О программе' })).toBeVisible();
	await expect(page.getByRole('button', { name: 'Скопировать' })).toBeVisible();
	await scene(page, c, 'about', bars, idleRevision);

	await importScenes(page, c, bars, idleRevision);
}

layoutCases((c) => {
	test('настройки', async ({ page, request }) => {
		test.setTimeout(90_000);
		const idleRevision = await prepareLayout(page, c, await settingsPoint(request));
		const bars = [banner(page), ...(c.phone ? [bottomNav(page)] : [])];
		// На телефоне переход из списка разделов проверяется вместе с нижней навигацией.
		if (!c.phone) {
			await page.goto('/settings/appearance');
			await expect(page.getByRole('heading', { name: 'Внешний вид' })).toBeVisible();
			await scene(page, c, 'appearance', bars, idleRevision);
		}
		await serverSettingsScenes(page, c, bars, idleRevision);
	});
});
