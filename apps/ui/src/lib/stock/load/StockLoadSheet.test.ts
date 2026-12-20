import { ru } from '#lib/i18n/ru.js';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeAll, beforeEach, expect, it, vi } from 'vitest';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockSourceTable } from '$api/StockSourceTable';
import { ApiError } from '#lib/api/client.js';
import { app } from '#lib/app/context.svelte.js';
import { resetSession } from '#lib/app/session-reset.js';
import { access, invalid } from '../catalog/offers.test-helper.js';
import { data } from '../categories.test-helper.js';
import { stockItem } from '../places.test-helper.js';
import { create, free, insert, preview, ready, table } from './fixtures.test-helper.js';
import StockLoadSheet from './StockLoadSheet.svelte';

const beforeNavigate = vi.hoisted(() => vi.fn());
vi.mock('$app/navigation', () => ({ afterNavigate: vi.fn(), beforeNavigate }));
vi.mock('$app/state', () => ({ navigating: { to: null } }));
const api = vi.hoisted(() => ({
	readStockSource: vi.fn(),
	applyStockLoad: vi.fn(),
	previewStockLoad: vi.fn(),
	stockSuppliers: vi.fn(),
	watchListChanges: vi.fn(),
	listStock: vi.fn()
}));
vi.mock('#lib/api/stock-catalog.js', () => api);
vi.mock('#lib/api/order-events.js', () => api);
vi.mock('#lib/api/stock.js', () => api);
beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
beforeEach(() => {
	vi.resetAllMocks();
	access();
	api.stockSuppliers.mockResolvedValue(['Вектор', 'Спектр']);
	api.watchListChanges.mockReturnValue(() => {});
});

function show(preferredPoint?: number | null) {
	const calls = {
		onclose: vi.fn(),
		onchanged: vi.fn(),
		onopenitem: vi.fn(),
		oncatalog: vi.fn(),
		onshowdeleted: vi.fn()
	};
	render(
		StockLoadSheet,
		{ ...calls, categories: data.categories, categoryId: 2, preferredPoint },
		{ wrapper: Tooltip.Provider }
	);
	return calls;
}
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const check = (name: string | RegExp) => screen.getByRole('checkbox', { name });
const combo = (name: string | RegExp) => screen.getByRole('combobox', { name });
const press = async (name: string | RegExp) =>
	userEvent.click(await screen.findByRole('button', { name }));
const source = () => screen.getByRole('textbox', { name: 'Список наименований' });
const choose = async (name: string | RegExp, option: string) => {
	await userEvent.click(combo(name));
	await userEvent.click(await screen.findByText(option, { selector: '[role="option"]' }));
};
const paste = async (text = 'Модуль') => fireEvent.input(source(), { target: { value: text } });
async function file(name = 'Тест.xlsx', content = 'пример') {
	await userEvent.click(screen.getByRole('radio', { name: 'Выбрать файл' }));
	await fireEvent.change(document.querySelector('input[type="file"]')!, {
		target: { files: [new File([content], name)] }
	});
}
function book() {
	return table(
		[
			['Товар', 'Код', 'Цена', 'Остаток'],
			['Дисплей', 'D-031', '1250,50', '10']
		],
		{ format: 'xlsx', sheet: 0 }
	);
}

it('Простая вставка одного столбца, Enter и возврат к настройкам без потери выбора', async () => {
	show();
	expect(check('В справочник')).toBeChecked();
	expect(check('На склад')).not.toBeChecked();
	api.readStockSource.mockResolvedValue(table([['Чёрный, OLED'], ['Белый']]));
	api.previewStockLoad
		.mockResolvedValueOnce(preview(ready(1), ready(2)))
		.mockResolvedValueOnce(
			preview(ready(1), { source_row: 2, status: 'skipped', allowed: ['insert'] })
		);
	await userEvent.type(source(), 'Чёрный, OLED{Enter}Белый');
	expect(source()).toHaveValue('Чёрный, OLED\nБелый');
	expect(api.previewStockLoad).not.toHaveBeenCalled();
	await press('Проверить строки');
	const row = await screen.findByRole('checkbox', { name: 'В справочник, строка 2' });
	expect(screen.getByRole('heading', { name: /Проверка/ })).toHaveFocus();
	expect(api.readStockSource.mock.calls[0]!.slice(0, 2)).toEqual([
		{ format: 'paste' },
		'Чёрный, OLED\nБелый'
	]);
	expect(api.previewStockLoad.mock.calls[0]![0]).toStrictEqual({
		options: { catalog: true, stock: false, supplier: '', use_price: false },
		rows: [
			{ source_row: 1, name: 'Чёрный, OLED' },
			{ source_row: 2, name: 'Белый' }
		]
	});
	await userEvent.click(row);
	await press('Назад');
	expect(source()).toHaveValue('Чёрный, OLED\nБелый');
	expect(screen.getByRole('heading', { name: /Источник и поля/ })).toHaveFocus();
	await press('Проверить строки');
	await screen.findByRole('button', { name: 'Импортировать 1 строку' });
	expect(api.previewStockLoad.mock.calls[1]![0].rows[1].choice.offer).toBe('skip');
	expect(api.applyStockLoad).not.toHaveBeenCalled();
	await press('Импортировать 1 строку');
	expect(api.applyStockLoad.mock.calls[0]![0].rows).toStrictEqual([
		{ row: { source_row: 1, name: 'Чёрный, OLED', choice: insert }, token: 'проверено-1' }
	]);
});

it('Лист и заголовки, два назначения, поставщик, точка и категория выбираются до проверки', async () => {
	show();
	api.readStockSource.mockResolvedValue(book());
	api.previewStockLoad.mockResolvedValue(
		preview(
			ready(2, {
				choice: create,
				allowed: ['insert', 'create', 'link'],
				item_price: 0,
				price: 125050
			})
		)
	);
	await userEvent.click(check('На склад'));
	await file();
	expect(await screen.findByText('D-031')).toBeVisible();
	expect(combo('Лист')).toHaveTextContent('Декабрь');
	expect(combo('Точка')).toHaveTextContent('Центр');
	expect(button('Категория')).toHaveTextContent('Ноутбуки › Матрицы');
	expect(check('Первая строка — заголовки')).toBeChecked();
	expect(check('Взять цену для новых позиций')).not.toBeChecked();
	await userEvent.type(combo('Поставщик'), 'Век{Enter}');
	expect(api.previewStockLoad).not.toHaveBeenCalled();
	expect(combo('Поставщик')).toHaveValue('Вектор');
	await press('Проверить строки');
	await screen.findByRole('checkbox', { name: 'На склад, строка 2' });
	expect(api.previewStockLoad.mock.calls[0]![0]).toStrictEqual({
		options: {
			catalog: true,
			stock: true,
			supplier: 'Вектор',
			category_id: 2,
			service_point_id: 1,
			use_price: false
		},
		rows: [{ source_row: 2, name: 'Дисплей', sku: 'D-031', price: '1250,50' }]
	});
	await press('Назад');
	expect(combo('Поставщик')).toHaveValue('Вектор');
	expect(check('На склад')).toBeChecked();
	expect(screen.getByText('D-031')).toBeVisible();
});

it('Только на склад исключает поставщика и SKU, назначенная цена включается с возможностью снять её', async () => {
	show(null);
	api.readStockSource.mockResolvedValue(book());
	api.previewStockLoad.mockResolvedValue(
		preview(ready(2, { choice: { ...create, offer: 'skip' }, allowed: ['create'], item_price: 0 }))
	);
	await userEvent.click(check('На склад'));
	await userEvent.click(check('В справочник'));
	await file();
	await screen.findByText('D-031');
	expect(combo('Точка')).toHaveTextContent('Без точки');
	expect(screen.queryByRole('combobox', { name: 'Поставщик' })).toBeNull();
	expect(button('Включить справочник')).toBeVisible();
	expect(check('Взять цену для новых позиций')).toBeChecked();
	await userEvent.click(check('Взять цену для новых позиций'));
	await press('Проверить строки');
	await screen.findByRole('checkbox', { name: 'На склад, строка 2' });
	expect(api.previewStockLoad.mock.calls[0]![0]).toStrictEqual({
		options: { catalog: false, stock: true, supplier: '', category_id: 2, use_price: false },
		rows: [{ source_row: 2, name: 'Дисплей', price: '1250,50' }]
	});
});

it('Не назначает столбец дважды и не начинает проверку без названия', async () => {
	show();
	api.readStockSource.mockResolvedValue(
		table(
			[
				['А', 'Б', 'В'],
				['Деталь', 'Код', '2']
			],
			{ format: 'csv', encoding: 'utf8', delimiter: 'semicolon' }
		)
	);
	await file('Файл.csv');
	await screen.findByText('Деталь');
	expect(check('Первая строка — заголовки')).not.toBeChecked();
	await press('Проверить строки');
	expect(api.previewStockLoad).not.toHaveBeenCalled();
	expect(combo(/Столбец A/)).toHaveFocus();
	await choose(/Столбец A/, 'Наименование');
	await choose(/Столбец C/, 'Цена');
	await userEvent.click(combo(/Столбец B/));
	await fireEvent.click(await screen.findByText('Цена', { selector: '[role="option"]' }));
	expect(combo(/Столбец B/)).toHaveTextContent('Пропустить');
	expect(combo(/Столбец C/)).toHaveTextContent('Цена');
	expect(screen.queryByRole('option', { name: 'Количество' })).toBeNull();
});

it('CSV можно прочитать повторно с другой кодировкой и разделителем', async () => {
	show();
	const csv = table([['A'], ['B']], {
		format: 'csv',
		encoding: 'windows1251',
		delimiter: 'semicolon'
	});
	api.readStockSource
		.mockResolvedValueOnce(csv)
		.mockResolvedValueOnce({ ...csv, options: { ...csv.options, encoding: 'utf8' } })
		.mockResolvedValueOnce({
			...csv,
			options: { ...csv.options, encoding: 'utf8', delimiter: 'tab' }
		});
	await file('список.CSV');
	await screen.findByText('B');
	await choose('Кодировка', 'UTF-8');
	await waitFor(() => expect(api.readStockSource).toHaveBeenCalledTimes(2));
	await choose('Разделитель', 'Табуляция');
	expect(api.readStockSource.mock.calls[2]![0]).toStrictEqual({
		format: 'csv',
		encoding: 'utf8',
		delimiter: 'tab'
	});
});

it('Смена листа во время проверки отменяет старый запрос и очищает выбор', async () => {
	show();
	const delayed = Promise.withResolvers<StockLoadPreview>();
	api.readStockSource
		.mockResolvedValueOnce(book())
		.mockResolvedValueOnce(table([['Товар'], ['Шлейф']], { format: 'xlsx', sheet: 1 }));
	api.previewStockLoad
		.mockReturnValueOnce(delayed.promise)
		.mockResolvedValueOnce(preview(ready(2)));
	await file();
	await screen.findByText('D-031');
	await press('Проверить строки');
	await choose('Лист', 'Январь');
	await screen.findByText('Шлейф');
	expect(api.previewStockLoad.mock.calls[0]![1].aborted).toBe(true);
	delayed.resolve(preview(ready(2)));
	await press('Проверить строки');
	expect(await screen.findByRole('button', { name: 'Импортировать 1 строку' })).toBeEnabled();
	expect(api.previewStockLoad.mock.calls[1]![0].rows).toStrictEqual([
		{ source_row: 2, name: 'Шлейф' }
	]);
});

it('При слишком большом первом листе можно загрузить второй из той же книги', async () => {
	show();
	api.readStockSource
		.mockRejectedValueOnce(invalid('rows', 'too_many', 'Слишком много столбцов'))
		.mockResolvedValueOnce({ ...book(), rows: [], options: { format: 'xlsx', sheets_only: true } })
		.mockResolvedValueOnce(table([['Товар'], ['Шлейф']], { format: 'xlsx', sheet: 1 }));
	await file();
	expect(await screen.findByText(/Слишком много столбцов/)).toBeVisible();
	expect(api.readStockSource.mock.calls[1]![0]).toEqual({ format: 'xlsx', sheets_only: true });
	await choose('Лист', 'Январь');
	expect(await screen.findByText('Шлейф')).toBeVisible();
	expect(api.readStockSource.mock.calls[2]![0]).toStrictEqual({ format: 'xlsx', sheet: 1 });
});

it('После неподдерживаемого файла, превышения размера и HTTP 413 данные не проверяются', async () => {
	show();
	api.readStockSource.mockRejectedValue(new ApiError(413, 'validation', 'Большой файл', null));
	await file('старый.xls');
	expect(await screen.findByText(/Выберите.*CSV.*XLSX/i)).toBeVisible();
	await file('прайс.csv', 'я'.repeat(4 * 1024 * 1024 + 1));
	expect(await screen.findByText(/8 МиБ.*разделите/i)).toBeVisible();
	expect(api.readStockSource).not.toHaveBeenCalled();
	await file('прайс.csv');
	expect(await screen.findByText(/8 МиБ.*разделите/i)).toBeVisible();
	expect(api.readStockSource).toHaveBeenCalledTimes(1);
	expect(api.previewStockLoad).not.toHaveBeenCalled();
});

it('Старый сервер, просмотр без записи и отсутствие просмотра закрывают импорт до запросов', () => {
	access(['stock_view']);
	show();
	expect(screen.queryByRole('dialog')).toBeNull();
	access(['stock_edit']);
	show();
	expect(screen.queryByRole('dialog')).toBeNull();
	access();
	app.set({
		me: app.me,
		server: { ...app.server, stock_catalog: false },
		settings: app.settings,
		statuses: [],
		points: []
	});
	show();
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(api.stockSuppliers).not.toHaveBeenCalled();
});

it('Право изменения позволяет сверять предложения и связывать, без создания позиций', async () => {
	access(['stock_view', 'stock_edit']);
	show();
	api.readStockSource.mockResolvedValue(table([['A']]));
	api.previewStockLoad.mockResolvedValue(preview({ source_row: 1, status: 'no_access' }));
	await userEvent.click(check('На склад'));
	expect(screen.queryByRole('combobox', { name: 'Точка' })).toBeNull();
	expect(check('В справочник')).toBeDisabled();
	await paste('A');
	await press('Проверить строки');
	expect(await screen.findByRole('button', { name: 'Импортировать 0 строк' })).toBeDisabled();
	expect(screen.getByText('Нет прав')).toBeVisible();
});

it('Выход с введённым списком требует решения. Смена пользователя закрывает его и прерывает отправку', async () => {
	const pending = Promise.withResolvers<StockSourceTable>();
	api.readStockSource.mockReturnValue(pending.promise);
	const c = show();
	await paste();
	await press('Проверить строки');
	await press('Отмена');
	const alert = within(await screen.findByRole('alertdialog'));
	await userEvent.click(alert.getByRole('button', { name: 'Отмена' }));
	expect(source()).toHaveValue('Модуль');
	expect(c.onclose).not.toHaveBeenCalled();
	resetSession();
	await waitFor(() => expect(c.onclose).toHaveBeenCalledTimes(1));
	expect(api.readStockSource.mock.calls[0]![2].aborted).toBe(true);
	pending.resolve(table([['A']]));
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	expect(api.previewStockLoad).not.toHaveBeenCalled();
});

async function reviewFile(reply: StockLoadPreview, source = book()) {
	const c = show();
	api.readStockSource.mockResolvedValue(source);
	api.previewStockLoad.mockResolvedValue(reply);
	await userEvent.click(check('На склад'));
	await file();
	await waitFor(() => expect(combo('Лист')).toBeVisible());
	await press('Проверить строки');
	await screen.findByRole('button', { name: /Импортировать/ });
	return c;
}

it('Числовой код подтверждается отдельно, неверная цена заменяется через MoneyInput, старые признаки очищены', async () => {
	const source = book();
	source.rows[1]!.cells[1] = { column: 1, text: '12', kind: 'number' };
	source.rows[1]!.cells[2] = { column: 2, text: '1.005', kind: 'number', currency: '€' };
	await reviewFile(
		preview({
			source_row: 2,
			status: 'invalid',
			errors: [
				{ field: 'sku', code: 'confirm_number', message: 'Сверьте код' },
				{ field: 'price', code: 'currency', message: 'Исправьте валюту' }
			]
		}),
		source
	);
	await press('К первой ошибке');
	expect(screen.getByText(/Сверьте код$/)).toBeVisible();
	expect(screen.getByText(/Исправьте валюту/)).toBeVisible();
	await userEvent.click(check(/Подтверждаю.*12/));
	await press('Исправить строку');
	const editor = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	await userEvent.type(editor.getByRole('textbox', { name: 'Артикул поставщика' }), '{Home}00');
	await userEvent.click(editor.getByRole('checkbox', { name: 'Заменить цену' }));
	await userEvent.type(editor.getByRole('textbox', { name: 'Цена' }), '1250,50');
	await userEvent.click(editor.getByRole('button', { name: 'Применить исправления' }));
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows).toStrictEqual([
		{ source_row: 2, name: 'Дисплей', sku: '0012', price: '1 250,50' }
	]);
});

it('Непустые отличия показывают старую и нулевую новую цены, создание по сохранённому отделено от обновления', async () => {
	const source = book();
	source.rows[1]!.cells[2]!.text = '0';
	await reviewFile(
		preview({
			source_row: 2,
			status: 'compare',
			price: 0,
			offer: { ...free, name: 'Дисплей прошлый', price: 45000 },
			differences: ['name', 'price'],
			allowed: ['update', 'use_saved', 'create', 'link']
		}),
		source
	);
	await press(/^Строка 2,/);
	expect(check(/Цена.*450.*→.*0/)).not.toBeChecked();
	await press('Создать по сохранённому предложению');
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows[0].choice).toMatchObject({
		offer: 'skip',
		stock: 'create',
		use_saved: true
	});
	await userEvent.click(check(/Цена.*450.*→.*0/));
	await press('Обновить выбранные поля и создать');
	await press('Проверить снова');
	const choice = api.previewStockLoad.mock.calls[2]![0].rows[0].choice;
	expect(choice).toMatchObject({ offer: { update: ['price'] }, stock: 'create' });
	expect(choice).not.toHaveProperty('use_saved');
});

it('Из совпадений можно выбрать другую действующую позицию с версией через поиск', async () => {
	await reviewFile(
		preview(
			ready(2, {
				allowed: ['insert', 'create_separate', 'link'],
				matches: {
					total: 1,
					examples: [
						{
							id: 33,
							display_name: 'Дисплей',
							model: 'X',
							color: 'Белый',
							version: 2,
							deleted: false
						}
					]
				}
			})
		)
	);
	api.listStock.mockResolvedValue({
		items: [
			stockItem({
				id: 41,
				version: 7,
				display_name: 'Другой модуль',
				brand: 'Марка',
				price: 125000
			})
		],
		total: 1
	});
	await press(/^Строка 2,/);
	expect(button(/Связать с арт. 33/)).toBeVisible();
	expect(button(/Создать отдельно/)).toBeVisible();
	await press('Найти на складе');
	const search = screen.getByRole('searchbox', { name: 'Поиск по всему складу' });
	await userEvent.type(search, 'Другой{Enter}');
	await press(/Другой модуль.*Арт\. 41.*Марка.*1\s250\s₽/);
	expect(api.listStock.mock.lastCall![0]).toMatchObject({ as_text: true, query: 'Другой' });
	expect(api.previewStockLoad).toHaveBeenCalledTimes(1);
	expect(api.applyStockLoad).not.toHaveBeenCalled();
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows[0].choice).toMatchObject({
		offer: 'insert',
		stock: { link: { id: 41, version: 7 } }
	});
});

it('Нераспознанная категория оставляет выбор без категории и пропуск создания с сохранением исходного пути', async () => {
	const source = table(
		[
			['Товар', 'Категория'],
			['Дисплей', 'Исходная']
		],
		{ format: 'xlsx', sheet: 0 }
	);
	await reviewFile(
		preview({
			source_row: 2,
			status: 'invalid',
			allowed: ['insert', 'create', 'link'],
			errors: [{ field: 'category_path', code: 'unknown', message: 'Выберите другую категорию' }]
		}),
		source
	);
	await press('К первой ошибке');
	expect(button('Категория')).toBeVisible();
	await press('Без категории');
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows[0]).toMatchObject({
		category_path: 'Исходная',
		choice: { category: 'none', stock: 'create' }
	});
	await press('Пропустить склад');
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[2]![0].rows[0].choice).toMatchObject({
		offer: 'auto',
		stock: 'skip'
	});
});

it('Спор двух вариантов одного ключа разрешается явным пропуском лишней строки', async () => {
	const source = table(
		[
			['Наименование', 'Код', 'Цена'],
			['А', '12', '10'],
			['Б', '12', '20']
		],
		{ format: 'xlsx', sheet: 0 }
	);
	await reviewFile(
		preview(
			{ source_row: 2, status: 'conflict', conflict_with: 3 },
			{ source_row: 3, status: 'conflict', conflict_with: 2 }
		),
		source
	);
	await press(/^Строка 3,/);
	await press('Пропустить строку');
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows[1].choice).toMatchObject({
		offer: 'skip',
		stock: 'skip'
	});
	expect(api.previewStockLoad.mock.calls[1]![0].rows[0]).not.toHaveProperty('choice');
});

it('Повторное чтение после ошибки использует тот же файл и параметры, замена отменяет предыдущее чтение', async () => {
	const pending = Promise.withResolvers<StockSourceTable>();
	api.readStockSource
		.mockRejectedValueOnce(new ApiError(500, 'network', 'Ошибка сети', null))
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValueOnce(table([['Товар'], ['Новый лист']], { format: 'xlsx', sheet: 0 }));
	show();
	await file();
	await screen.findByText('Ошибка сети');
	await press(ru.common.retry);
	expect(api.readStockSource.mock.calls[1]![0]).toEqual({ format: 'xlsx' });
	expect(api.readStockSource.mock.calls[1]![1]).toBe(api.readStockSource.mock.calls[0]![1]);
	await file('Новое.xlsx');
	await screen.findByText('Новый лист');
	expect(api.readStockSource.mock.calls[1]![2].aborted).toBe(true);
	pending.resolve(book());
	await waitFor(() => expect(screen.queryByText('D-031')).toBeNull());
	expect(screen.getByText('Новый лист')).toBeVisible();
});

it('Отзыв права изменения прерывает проверку даже при сохранённом праве добавления', async () => {
	const c = show();
	const pending = Promise.withResolvers<StockLoadPreview>();
	api.readStockSource.mockResolvedValue(table([['A']]));
	api.previewStockLoad.mockReturnValue(pending.promise);
	await paste('A');
	await press('Проверить строки');
	await waitFor(() => expect(api.previewStockLoad).toHaveBeenCalledTimes(1));
	access(['stock_view', 'stock_create']);
	await waitFor(() => expect(c.onclose).toHaveBeenCalledTimes(1));
	expect(api.previewStockLoad.mock.calls[0]![1].aborted).toBe(true);
	pending.resolve(preview(ready(1)));
	access();
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	expect(api.applyStockLoad).not.toHaveBeenCalled();
});

it('Архивирование выбранной точки закрывает подтверждение до явного выбора на первом шаге', async () => {
	await reviewFile(
		preview(ready(2, { choice: create, allowed: ['insert', 'create', 'link'], item_price: 0 }))
	);
	access(undefined, []);
	expect(await screen.findByText(/Точка недоступна/)).toBeVisible();
	expect(button('Импортировать 1 строку')).toBeDisabled();
	await press('Назад');
	expect(combo('Точка')).toHaveAttribute('aria-invalid', 'true');
	await choose('Точка', 'Без точки');
	expect(button('Проверить строки')).toBeEnabled();
});

it('Неверное исправление цены остаётся в окне с фокусом и не меняет проверенную строку', async () => {
	await reviewFile(preview(ready(2, { price: 125050 })));
	await press(/^Строка 2,/);
	await press('Исправить строку');
	const editor = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	await userEvent.click(editor.getByRole('checkbox', { name: 'Заменить цену' }));
	const field = editor.getByRole('textbox', { name: 'Цена' });
	await userEvent.clear(field);
	await userEvent.type(field, '1,005');
	await userEvent.click(editor.getByRole('button', { name: 'Применить исправления' }));
	expect(field).toHaveAttribute('aria-invalid', 'true');
	expect(field).toHaveFocus();
	expect(api.previewStockLoad).toHaveBeenCalledTimes(1);
});

it('До ответа подтверждения двойной щелчок не отправляет вторую команду', async () => {
	api.readStockSource.mockResolvedValue(table([['A']]));
	api.previewStockLoad.mockResolvedValue(preview(ready(1)));
	const pending = Promise.withResolvers<void>();
	const c = show();
	api.applyStockLoad.mockReturnValue(pending.promise);
	await paste('A');
	await press('Проверить строки');
	const confirm = await screen.findByRole('button', { name: 'Импортировать 1 строку' });
	await userEvent.dblClick(confirm);
	expect(api.applyStockLoad).toHaveBeenCalledTimes(1);
	await press('Закрыть');
	const cancel = vi.fn();
	beforeNavigate.mock.calls[0]![0]({ cancel, to: null, willUnload: true });
	expect(cancel).toHaveBeenCalledOnce();
	expect(c.onclose).not.toHaveBeenCalled();
	pending.resolve();
});

it('Точную связь с удалённой позицией видит только сотрудник с правом удаления', async () => {
	access(['stock_view', 'stock_create', 'stock_edit', 'stock_delete']);
	const c = await reviewFile(
		preview({
			source_row: 2,
			status: 'linked',
			offer: { ...free, link: { kind: 'deleted', id: 418 } }
		})
	);
	await press(/^Строка 2,/);
	await press(/Удалённые.*418/);
	const alert = within(await screen.findByRole('alertdialog'));
	await userEvent.click(alert.getByRole('button', { name: 'Закрыть форму' }));
	expect(c.onshowdeleted).toHaveBeenCalledWith(418);
	expect(screen.queryByRole('button', { name: 'Найти на складе' })).toBeNull();
});

it('Сопоставление из 64 столбцов сохраняет исходную букву, пример и ручной выбор', async () => {
	const data = table([['Товар'], ['A']], { format: 'csv', encoding: 'utf8', delimiter: 'tab' });
	data.rows[1]!.cells.push({ column: 63, text: 'А-012', kind: 'text' });
	api.readStockSource.mockResolvedValue(data);
	api.previewStockLoad.mockResolvedValue(preview(ready(2)));
	show();
	await file('колонки.csv');
	await screen.findByText('А-012');
	await choose('Столбец BL', 'Артикул поставщика');
	await press('Проверить строки');
	expect(api.previewStockLoad.mock.calls[0]![0].rows).toEqual([
		{ source_row: 2, name: 'A', sku: 'А-012' }
	]);
});

it('Смена точки, категории и переноса цены сохраняет исправления, пропуски и выбранную связь', async () => {
	const source = table(
		[
			['Товар', 'Код', 'Цена'],
			['Экран', 'E-1', '20'],
			['Рамка', 'R-2', '30'],
			['Шлейф', 'S-3', '40']
		],
		{ format: 'xlsx', sheet: 0 }
	);
	const first = ready(2, {
		choice: create,
		allowed: ['create', 'insert'],
		item_price: 0,
		price: 2000
	});
	const match = {
		id: 418,
		version: 3,
		display_name: 'Шлейф',
		model: 'S2',
		color: '',
		deleted: false
	};
	await reviewFile(
		preview(
			first,
			ready(3),
			ready(4, {
				allowed: ['insert', 'link', 'create_separate'],
				matches: { total: 1, examples: [match] }
			})
		),
		source
	);
	await userEvent.click(check('В справочник, строка 3'));
	await press(/^Строка 4,/);
	await press('Связать с арт. 418');
	await press(/^Строка 2,/);
	await press('Исправить строку');
	const edit = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	await userEvent.type(edit.getByRole('textbox', { name: 'Наименование' }), ' S2');
	await userEvent.click(edit.getByRole('button', { name: 'Применить исправления' }));
	await press('Назад');
	await choose('Точка', 'Без точки');
	await press('Категория');
	await userEvent.click(await screen.findByText('Без категории', { selector: 'button' }));
	await userEvent.click(check('Взять цену для новых позиций'));
	api.previewStockLoad.mockResolvedValueOnce(
		preview(
			{ ...first, item_price: 2000 },
			{ source_row: 3, status: 'skipped' },
			ready(4, { target: match, choice: { ...insert, stock: { link: { id: 418, version: 3 } } } })
		)
	);
	await press('Проверить строки');
	const input = api.previewStockLoad.mock.calls[1]![0];
	expect(input.options).toStrictEqual({
		catalog: true,
		stock: true,
		supplier: '',
		use_price: true
	});
	expect(input.rows).toStrictEqual([
		{ source_row: 2, name: 'Экран S2', sku: 'E-1', price: '20' },
		{
			source_row: 3,
			name: 'Рамка',
			sku: 'R-2',
			price: '30',
			choice: { offer: 'skip', stock: 'skip', category: 'auto' }
		},
		{
			source_row: 4,
			name: 'Шлейф',
			sku: 'S-3',
			price: '40',
			choice: { offer: 'insert', stock: { link: { id: 418, version: 3 } }, category: 'auto' }
		}
	]);
	expect(api.readStockSource).toHaveBeenCalledTimes(1);
});

it('Явное подтверждение переноса, ответ потерян, закрытие с предупреждением, точный повтор и переход к позиции', async () => {
	const checked = preview(ready(2, { choice: create, item_price: 0 }));
	checked.pending_import_id = 33;
	api.applyStockLoad.mockRejectedValueOnce(new Error()).mockResolvedValueOnce({
		summary: checked.summary,
		rows: [{ source_row: 2, offer_id: 11, item_id: 42 }]
	});
	const c = await reviewFile(checked);
	expect(screen.getByText(/После добавления позиций/)).toBeVisible();
	expect(button('Только в справочник')).toBeVisible();
	expect(button('Импортировать 1 строку')).toBeDisabled();
	await userEvent.click(check(/без переноса старого склада/));
	await press('Импортировать 1 строку');
	expect(api.applyStockLoad.mock.calls[0]![0].acknowledged_import_id).toBe(33);
	await screen.findByRole('button', { name: /Повторить/ });
	expect(screen.queryByRole('button', { name: 'Назад' })).toBeNull();
	await press('Закрыть');
	const warning = within(await screen.findByRole('alertdialog'));
	expect(warning.getByText(/журнал/)).toBeVisible();
	await userEvent.click(warning.getByRole('button', { name: 'Отмена' }));
	await press(/Повторить/);
	expect(api.applyStockLoad.mock.calls[1]![0]).toEqual(api.applyStockLoad.mock.calls[0]![0]);
	await press(/Открыть позицию.*42/);
	expect(c.onopenitem).toHaveBeenCalledWith(42);
	expect(c.onchanged).toHaveBeenCalled();
});

it('Итоги отдельно показывают одну подтверждённую и одну пропущенную строку', async () => {
	const first = ready(1);
	api.readStockSource.mockResolvedValue(table([['Дисплей'], ['Дисплей']]));
	api.previewStockLoad.mockResolvedValue(
		preview(first, { source_row: 2, status: 'duplicate', duplicate_of: 1 })
	);
	api.applyStockLoad.mockResolvedValue({
		summary: preview(first).summary,
		rows: [{ source_row: 1, offer_id: 11, item_id: null }]
	});
	show();
	await paste('Дисплей\nДисплей');
	await press('Проверить строки');
	await press('Импортировать 1 строку');
	await screen.findByRole('button', { name: 'Готово' });
	expect.soft(screen.getByText(/^Подтверждено/)).toHaveTextContent(/^Подтверждено 1 из 1$/);
	expect(screen.getByRole('heading', { name: /^Пропущено/ })).toHaveTextContent(
		'Пропущено строк · 1'
	);
	expect(screen.getByText('Строка 2 · Повтор строки 1')).toBeVisible();
});

it('Проверка остатка после конфликта не повторяет первую часть, смена точки и возврат не сбрасывают ограничение', async () => {
	const lines = Array.from({ length: 501 }, (_, i) => ['Позиция ' + i]);
	const parts = lines.map((_, i) => ready(i + 2, { choice: create, item_price: 0 }));
	const c = show();
	api.readStockSource.mockResolvedValue(table([['Товар'], ...lines], { format: 'xlsx', sheet: 0 }));
	api.previewStockLoad
		.mockResolvedValueOnce(preview(...parts))
		.mockResolvedValue(preview(parts[500]!));
	api.applyStockLoad
		.mockResolvedValueOnce({
			summary: preview(...parts.slice(0, 500)).summary,
			rows: parts
				.slice(0, 500)
				.map((r) => ({ source_row: r.source_row, offer_id: r.source_row, item_id: r.source_row }))
		})
		.mockRejectedValueOnce(invalid('rows', 'stale', 'Данные изменились'))
		.mockResolvedValueOnce({
			summary: preview(parts[500]!).summary,
			rows: [{ source_row: 502, offer_id: 801, item_id: 1024 }]
		});
	await userEvent.click(check('На склад'));
	await file();
	await screen.findByRole('combobox', { name: 'Лист' });
	expect(check('Первая строка — заголовки')).toBeChecked();
	await press('Проверить строки');
	await screen.findByRole('button', { name: 'Импортировать 501 строку' });
	expect(screen.getByText(/2 части/)).toBeVisible();
	await press('Импортировать 501 строку');
	await screen.findByText(/Подтверждено 500/);
	expect(c.onchanged).toHaveBeenCalled();
	await press(/Проверить оставшиеся/);
	await screen.findByRole('button', { name: 'Импортировать 1 строку' });
	expect(
		api.previewStockLoad.mock.calls[1]![0].rows.map((r: { source_row: number }) => r.source_row)
	).toEqual([502]);
	await press('Назад');
	expect(screen.queryByRole('radio', { name: 'Выбрать файл' })).toBeNull();
	expect
		.soft(screen.getByText(/^Уже подтверждено/))
		.toHaveTextContent('Уже подтверждено 500 из 501.');
	expect.soft(screen.queryByText(/Выбрано наименование/)).toBeNull();
	expect(screen.getByText('К проверке · 1 строка')).toBeVisible();
	await choose('Точка', 'Без точки');
	expect(screen.getByText('К проверке · 1 строка')).toBeVisible();
	await press('Проверить строки');
	expect(api.previewStockLoad.mock.calls[2]![0].rows).toHaveLength(1);
	await press('Импортировать 1 строку');
	await screen.findByText(/Подтверждено 501/);
	expect(api.applyStockLoad.mock.calls[2]![0].rows).toHaveLength(1);
	expect(button('Готово')).toBeVisible();
}, 15000);

it('Отложенный перенос в режиме только на склад переключает назначения, возвращает код и сохраняет исправления', async () => {
	const checked = preview(ready(2, { choice: { ...create, offer: 'skip' }, item_price: 125050 }));
	checked.pending_import_id = 9;
	api.readStockSource.mockResolvedValue(book());
	api.previewStockLoad
		.mockResolvedValueOnce(checked)
		.mockResolvedValueOnce(checked)
		.mockResolvedValue(preview(ready(2)));
	show();
	await userEvent.click(check('На склад'));
	await userEvent.click(check('В справочник'));
	await file();
	await screen.findByText('D-031');
	await press('Проверить строки');
	await press(/^Строка 2,/);
	await press('Исправить строку');
	const edit = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	await userEvent.type(edit.getByRole('textbox', { name: 'Наименование' }), ' S2');
	await userEvent.click(edit.getByRole('button', { name: 'Применить исправления' }));
	await press('Проверить снова');
	await press('Только в справочник');
	await screen.findByRole('button', { name: 'Импортировать 1 строку' });
	expect(api.previewStockLoad.mock.calls[2]![0]).toEqual({
		options: { catalog: true, stock: false, supplier: '', use_price: false },
		rows: [{ source_row: 2, name: 'Дисплей S2', price: '1250,50', sku: 'D-031' }]
	});
	expect(api.applyStockLoad).not.toHaveBeenCalled();
	await press('Назад');
	expect(check('На склад')).not.toBeChecked();
	expect(check('В справочник')).toBeChecked();
});

it.each([8, 9])(
	'Только в справочник сверяет отметку обновления цены с версией предложения %s',
	async (version) => {
		const old = { ...free, price: 45000 };
		const compare = {
			offer: old,
			price: 125050,
			differences: ['price'] as ['price'],
			allowed: ['update', 'create', 'use_saved'] as ['update', 'create', 'use_saved']
		};
		await reviewFile(preview({ source_row: 2, status: 'compare', ...compare }));
		await press(/^Строка 2,/);
		await userEvent.click(check(/Цена.*450.*→/));
		await press('Обновить выбранные поля и создать');
		const withStock = preview(
			ready(2, { ...compare, choice: { ...create, offer: { update: ['price'] } }, item_price: 0 })
		);
		withStock.pending_import_id = 91;
		api.previewStockLoad.mockResolvedValueOnce(withStock).mockResolvedValueOnce(
			preview(
				ready(2, {
					...compare,
					offer: { ...old, version, price: version === 8 ? 45000 : 65000 },
					choice: { ...insert, offer: { update: ['price'] } }
				})
			)
		);
		await press('Проверить снова');
		await press('Только в справочник');
		expect(api.previewStockLoad.mock.calls[2]![0]).toMatchObject({
			options: { catalog: true, stock: false },
			rows: [{ choice: { offer: { update: ['price'] }, stock: 'skip' } }]
		});
		expect(api.applyStockLoad).not.toHaveBeenCalled();
		if (version === 8) {
			expect(button('Импортировать 1 строку')).toBeEnabled();
			expect(check(/Цена.*450.*→/)).toBeChecked();
		} else {
			expect(screen.queryByRole('button', { name: /Импортировать/ })).toBeNull();
			expect(button('Проверить снова')).toBeEnabled();
			expect(check(/Цена.*650.*→/)).not.toBeChecked();
			expect(screen.getByText(/Предложение изменилось. Сверьте/)).toBeVisible();
		}
	}
);

it('Добавление склада после повторной проверки сохраняет исправления и пропуск всей строки', async () => {
	show();
	api.readStockSource.mockResolvedValue(
		table([
			['Товар', 'Код', 'Цена'],
			['Плата', 'A-1', '350'],
			['Рамка', 'B-2', '500'],
			['Экран', 'C-3', '200']
		])
	);
	const skipped = { source_row: 3, status: 'skipped' as const, allowed: ['insert' as const] };
	api.previewStockLoad
		.mockResolvedValueOnce(preview(ready(2, { price: 35000 }), ready(3), ready(4)))
		.mockResolvedValueOnce(preview(ready(2, { price: 36500 }), skipped, ready(4)))
		.mockResolvedValueOnce(
			preview(
				ready(2, { price: 36500, choice: create, item_price: 0 }),
				skipped,
				ready(4, { choice: create, item_price: 0 })
			)
		);
	await paste('Товар\tКод\tЦена\nПлата\tA-1\t350\nРамка\tB-2\t500\nЭкран\tC-3\t200');
	await press('Проверить строки');
	await userEvent.click(check('В справочник, строка 3'));
	await press(/^Строка 2,/);
	await press('Исправить строку');
	const edit = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	await userEvent.type(edit.getByRole('textbox', { name: 'Наименование' }), ' S2');
	await userEvent.click(edit.getByRole('checkbox', { name: 'Заменить цену' }));
	const price = edit.getByRole('textbox', { name: 'Цена' });
	await userEvent.clear(price);
	await userEvent.type(price, '365');
	await userEvent.click(edit.getByRole('button', { name: 'Применить исправления' }));
	await press('Проверить снова');
	await press('Назад');
	await userEvent.click(check('На склад'));
	await press('Проверить строки');
	expect(api.previewStockLoad.mock.calls[2]![0]).toMatchObject({
		options: { catalog: true, stock: true },
		rows: [
			{ source_row: 2, name: 'Плата S2', sku: 'A-1', price: '365' },
			{ source_row: 3, name: 'Рамка', choice: { offer: 'skip', stock: 'skip' } },
			{ source_row: 4, name: 'Экран' }
		]
	});
	expect(api.readStockSource).toHaveBeenCalledTimes(1);
	expect(check('В справочник, строка 3')).not.toBeChecked();
	await press('Импортировать 2 строки');
	expect(api.applyStockLoad.mock.calls[0]![0].rows).toMatchObject([
		{ row: { source_row: 2, name: 'Плата S2', price: '365', choice: create } },
		{ row: { source_row: 4, choice: create } }
	]);
});

it('Смена назначения сохраняет правки, скрывает код без справочника и возвращает признак числовой ячейки', async () => {
	const source = book();
	source.rows[1]!.cells[1] = { column: 1, text: '31', kind: 'number' };
	const invalidRow = {
		source_row: 2,
		status: 'invalid' as const,
		errors: [{ field: 'sku', code: 'confirm_number', message: 'Проверьте код' }]
	};
	await reviewFile(preview(invalidRow), source);
	await press(/^Строка 2,/);
	await press('Исправить строку');
	const edit = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	await userEvent.type(edit.getByRole('textbox', { name: 'Наименование' }), ' S2');
	await userEvent.click(edit.getByRole('button', { name: 'Применить исправления' }));
	await press('Назад');
	await userEvent.click(check('В справочник'));
	const stock = preview(ready(2, { choice: { ...create, offer: 'skip' }, item_price: 125050 }));
	stock.pending_import_id = 98;
	api.previewStockLoad.mockResolvedValueOnce(stock).mockResolvedValueOnce(preview(invalidRow));
	await press('Проверить строки');
	expect(api.previewStockLoad.mock.calls[1]![0].rows).toStrictEqual([
		{ source_row: 2, name: 'Дисплей S2', price: '1250,50' }
	]);
	expect(screen.queryByText('31')).toBeNull();
	await press('Только в справочник');
	expect(api.previewStockLoad.mock.calls[2]![0].rows).toStrictEqual([
		{
			source_row: 2,
			name: 'Дисплей S2',
			price: '1250,50',
			sku: '31',
			cells: [{ field: 'sku', kind: 'number' }]
		}
	]);
	await press('К первой ошибке');
	expect(check('Подтверждаю числовой артикул 31')).not.toBeChecked();
	expect(api.applyStockLoad).not.toHaveBeenCalled();
});

it('отметка заголовков сохраняет назначенные вручную столбцы и явный пропуск', async () => {
	show();
	api.readStockSource.mockResolvedValue(
		table(
			[
				['Моя деталь', 'Код', 'Сумма', 'Цена'],
				['Дисплей', 'D-031', '1250', '10']
			],
			{ format: 'xlsx', sheet: 0 }
		)
	);
	await file();
	await screen.findByText('Дисплей');
	await choose(/Столбец A/, 'Наименование');
	await choose(/Столбец C/, 'Цена');
	await userEvent.click(check('Первая строка — заголовки'));
	expect(combo(/Столбец A/)).toHaveTextContent('Наименование');
	expect(combo(/Столбец C/)).toHaveTextContent('Цена');
	expect(combo(/Столбец B/)).toHaveTextContent('Артикул поставщика');
	expect(combo(/Столбец D/)).toHaveTextContent('Пропустить');
	await choose(/Столбец B/, 'Пропустить');
	await userEvent.click(check('Первая строка — заголовки'));
	expect(combo(/Столбец A/)).toHaveTextContent('Наименование');
	expect(combo(/Столбец C/)).toHaveTextContent('Цена');
	await userEvent.click(check('Первая строка — заголовки'));
	expect(combo(/Столбец B/)).toHaveTextContent('Пропустить');
});

it('правка строки по Ctrl+Enter ждёт закрытия подтверждения отмены', async () => {
	await reviewFile(preview(ready(2)));
	await press(/Строка 2, Дисплей/);
	await press('Исправить строку');
	const edit = within(await screen.findByRole('dialog', { name: 'Строка 2' }));
	const field = edit.getByRole('textbox', { name: 'Наименование' });
	await fireEvent.input(field, { target: { value: 'Замена' } });
	await userEvent.click(edit.getByRole('button', { name: 'Отмена' }));
	const confirm = within(await screen.findByRole('alertdialog'));
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(field).toBeInTheDocument();
	await userEvent.click(confirm.getByRole('button', { name: 'Отмена' }));
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(field).not.toBeInTheDocument();
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows[0].name).toBe('Замена');
});

it('пропуск ошибки отмечен в строке и после повторной проверки', async () => {
	await reviewFile(
		preview({
			source_row: 2,
			status: 'invalid',
			errors: [{ field: 'price', code: 'invalid', message: 'Проверьте цену' }]
		})
	);
	await press('К первой ошибке');
	await press('Пропустить строку');
	await press('Проверить снова');
	expect(await screen.findByRole('button', { name: /Строка 2, Дисплей, Пропуск/ })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'К первой ошибке' })).toBeNull();
});

it('над строками предлагает подтвердить все числовые артикулы после сверки примеров', async () => {
	const codes = ['532', '323', '884', '232'];
	const source = table([['Товар', 'Код'], ...codes.map((c) => ['Экран ' + c, c])], {
		format: 'xlsx',
		sheet: 0
	});
	for (const row of source.rows.slice(1)) row.cells[1]!.kind = 'number';
	const result = preview(
		...codes.map((_, i) => ({
			source_row: i + 2,
			status: 'invalid' as const,
			errors: [{ field: 'sku', code: 'confirm_number', message: 'Сверьте код' }]
		}))
	);
	await reviewFile(result, source);
	expect(
		await screen.findByText('Excel мог убрать начальные нули. Сверьте коды с прайсом')
	).toBeVisible();
	expect(screen.getByText(/4 строки.*532, 323, 884$/)).toBeVisible();
	await press('Подтвердить все');
	expect(screen.queryByRole('button', { name: 'Подтвердить все' })).toBeNull();
	await press('Проверить снова');
	expect(api.previewStockLoad.mock.calls[1]![0].rows).toEqual(
		codes.map((sku, i) =>
			expect.objectContaining({
				source_row: i + 2,
				sku,
				choice: { offer: 'auto', stock: 'auto', category: 'auto', confirm_numeric_sku: true }
			})
		)
	);
});
