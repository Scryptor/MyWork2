// @vitest-environment node
import { expect, it } from 'vitest';
import { assignColumn, columnLabel, defaultMapping, mapSource, replaceCell } from './mapping.js';
import { table } from './fixtures.test-helper.js';

it('Простая вставка одного столбца сохраняет запятые, текст и номера строк', () => {
	const source = table([['Дисплей iPhone 13, чёрный'], ['Деталь\nс рамкой']]);
	source.rows[1]!.source_row = 4;
	source.empty_rows = 2;
	expect(mapSource(source, defaultMapping(source))).toStrictEqual([
		{ source_row: 1, name: 'Дисплей iPhone 13, чёрный' },
		{ source_row: 4, name: 'Деталь\nс рамкой' }
	]);
});

it('Не потерять первую строку, даже если это похоже на заголовок', () => {
	const source = table([['Название'], ['Дисплей']]);
	expect(mapSource(source, defaultMapping(source))[0]).toStrictEqual({
		source_row: 1,
		name: 'Название'
	});
	const mixed = table([
		['Экран', '1'],
		['Плата', '3']
	]);
	expect(defaultMapping(mixed)).toEqual({ header: false, columns: [null, null] });
});

it.each([
	['Товар', 'Код', 'Цена'],
	['Наименование', 'SKU', 'Закупочная цена'],
	[' название ', 'Артикул поставщика', 'цена']
])('Лист и заголовки, включая «%s»', (title, code, price) => {
	const source = table(
		[
			[
				title,
				code,
				price,
				'Категория',
				'Тип запчасти',
				'Тип устройства',
				'Бренд',
				'Модель',
				'Цвет'
			],
			['A', '0012', '0', 'Платы › Комплект', 'Модуль', 'Телефон', 'Марка', 'X1', 'Белый']
		],
		{ format: 'xlsx', sheet: 1 }
	);
	expect(mapSource(source, defaultMapping(source))).toStrictEqual([
		{
			source_row: 2,
			name: 'A',
			sku: '0012',
			price: '0',
			category_path: 'Платы › Комплект',
			part_type: 'Модуль',
			device_type: 'Телефон',
			brand: 'Марка',
			model: 'X1',
			color: 'Белый'
		}
	]);
	expect(defaultMapping(source, false).columns).toEqual(Array(9).fill(null));
});

it('Не назначать цену дважды и не угадывать при совпадении заголовков', () => {
	const source = table(
		[
			['Товар', 'Цена', 'Закупочная цена', 'Цена за шт.'],
			['A', '1', '2', '3']
		],
		{ format: 'csv' }
	);
	const first = defaultMapping(source);
	expect(first.columns).toEqual(['name', null, null, null]);
	const next = assignColumn(first, 2, 'price');
	expect(assignColumn(next, 1, 'price')).toEqual(next);
	expect(mapSource(source, next)).toEqual([{ source_row: 2, name: 'A', price: '2' }]);
});

it('Нельзя перенести остаток поставщика, внутренний артикул, ячейки и совместимость', () => {
	const source = table(
		[
			[
				'Название',
				'Количество',
				'Остаток',
				'Артикул',
				'Ячейка',
				'Докупить при',
				'Совместимость',
				'Поставщик'
			],
			['A', '5', '10', '43', 'А31', '20', 'X', 'Тест']
		],
		{ format: 'csv' }
	);
	expect(mapSource(source, defaultMapping(source))).toStrictEqual([{ source_row: 2, name: 'A' }]);
});

it('Разреженные столбцы, формулы, числовой артикул, валюта и ошибка остаются без преобразований', () => {
	const source = table([['Товар', 'Код', 'Цена', 'Модель', 'Цвет'], []], { format: 'xlsx' });
	source.rows[1]!.cells = [
		{ column: 1, text: '12', kind: 'number' },
		{ column: 2, text: '1.005', kind: 'number', currency: '€' },
		{ column: 3, text: '', kind: 'formula' },
		{ column: 4, text: '#N/A', kind: 'error' },
		{ column: 63, text: 'нет', kind: 'unsupported' }
	];
	const mapping = defaultMapping(source);
	expect(mapping.columns).toHaveLength(64);
	expect([columnLabel(0), columnLabel(26), columnLabel(63)]).toEqual(['A', 'AA', 'BL']);
	const row = mapSource(source, mapping)[0]!;
	expect(row).toStrictEqual({
		source_row: 2,
		name: '',
		sku: '12',
		price: '1.005',
		color: '#N/A',
		cells: [
			{ field: 'sku', kind: 'number' },
			{ field: 'price', kind: 'number', currency: '€' },
			{ field: 'model', kind: 'formula' },
			{ field: 'color', kind: 'error' }
		]
	});
	expect(mapSource(source, assignColumn(mapping, 1, null))[0]).not.toHaveProperty('sku');
	const fixed = replaceCell(
		replaceCell(replaceCell(replaceCell(row, 'sku', '0012'), 'price', '0'), 'model', 'X1'),
		'color',
		''
	);
	expect(fixed).toStrictEqual({ source_row: 2, name: '', sku: '0012', price: '0', model: 'X1' });
	expect(row.cells).toHaveLength(4);
});

it.each(['csv', 'xlsx'] as const)(
	'Одностолбцовый файл %s без заголовков требует выбрать поле',
	(format) => {
		const source = table([['Цена'], ['100']], { format });
		expect(defaultMapping(source)).toEqual({ header: false, columns: [null] });
		expect(defaultMapping(source, true)).toEqual({ header: true, columns: ['price'] });
		expect(defaultMapping(table([['Название'], ['Плата']], { format }), false)).toEqual({
			header: false,
			columns: [null]
		});
	}
);
