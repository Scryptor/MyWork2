// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { builtins, catalog, hintFor, searchCatalog, suggestTemplate } from './catalog.js';
import { portShapes } from './ports.js';

describe('Справочник проверок', () => {
	it('для USB не требует отдельных результатов для зарядки и других функций', () => {
		const ports = searchCatalog('USB', 'ports');
		expect(ports.map((p) => p.key)).toEqual(
			expect.arrayContaining(['usb-a', 'usb-c', 'micro-usb', 'mini-usb', 'usb-b'])
		);
		for (const port of ports)
			expect(hintFor(port.key)).not.toMatch(/отдельно отметьте|отметьте отдельно/i);
	});

	it.each([
		['телефон', 'phone'],
		['СМАРТФОН', 'phone'],
		['  iPhone 15 Pro Max ', 'phone'],
		['Ноутбук', 'laptop'],
		['Нетбук ASUS', 'laptop'],
		['MacBook Pro', 'laptop'],
		['Моноблок', 'desktop'],
		['Системный блок', 'desktop'],
		['Компьютер', 'desktop'],
		['ПК', 'desktop'],
		['Игровая приставка', 'console'],
		['Игровая клавиатура', 'universal'],
		['Игровая консоль', 'console'],
		['Игровой ноутбук', 'laptop'],
		['Монитор игровой', 'display'],
		['Телевизионная приставка', 'universal'],
		['Мобильный роутер', 'universal'],
		['PlayStation 5', 'console'],
		['Телевизор', 'display'],
		['Монитор', 'display'],
		['Часы', 'watch'],
		['Наушники', 'headphones'],
		['Колонка', 'speaker'],
		['Видеорегистратор', 'camera'],
		['Планшетный компьютер', 'tablet'],
		['Чехол для ноутбука', 'universal'],
		['', 'universal']
	])('%s — подбирает подходящий набор', (device, id) => {
		expect(suggestTemplate(device)).toBe(id);
		expect(builtins.some((t) => t.id === id)).toBe(true);
	});

	it('заводские наборы помещаются в шаблон без коллизий ответов и без потери подсказок', () => {
		expect(new Set(builtins.map((t) => t.id)).size).toBe(builtins.length);
		for (const { items, name } of builtins) {
			expect(name.length).toBeLessThanOrEqual(48);
			expect(items.length).toBeGreaterThan(0);
			expect(items.length).toBeLessThanOrEqual(48);
			expect(new Set(items.map((i) => i.key)).size).toBe(items.length);
		}
		for (const item of catalog) {
			expect(item.key).toMatch(/^[a-z0-9_-]{1,48}$/);
			expect(item.icon).toMatch(/^[a-z0-9_-]{1,48}$/);
			expect(item.group.trim()).toMatch(/^.{1,32}$/);
			expect(item.label.trim()).toMatch(/^.{1,40}$/);
			expect(hintFor(item.key).trim()).not.toBe('');
		}
		expect(hintFor('arbitrary-key')).toBe('');
		expect(hintFor('constructor')).toBe('');
	});

	it('для телефона проверяет касания отдельно от картинки, а для ноутбука выделяет хранение, звук, сеть и порты', () => {
		const keys = (id: string) => builtins.find((t) => t.id === id)!.items.map((i) => i.key);
		expect(keys('phone')).toEqual(
			expect.arrayContaining(['screen', 'touch', 'earpiece', 'mic', 'charge', 'data'])
		);
		expect(keys('laptop')).toEqual(
			expect.arrayContaining(['drive', 'wifi', 'speakers', 'usb-c', 'hdmi'])
		);
	});

	it.each([
		['Вай-фай', 'wifi'],
		['тайп си', 'usb-c'],
		['usbc', 'usb-c'],
		['USB Type-C', 'usb-c'],
		['Mini DP', 'mini-dp'],
		['юсб а', 'usb-a'],
		['rj 45', 'rj45'],
		['display port', 'displayport'],
		['microSD', 'microsd'],
		['лайтнинг', 'lightning'],
		['SMART', 'drive'],
		['тачскрин', 'touch']
	])('находит «%s» с разными обозначениями и пунктуацией', (q, key) => {
		expect(searchCatalog(q).map((i) => i.key)).toContain(key);
	});
	it('силуэты HDMI, USB и LAN различимы, у каждого разъёма есть свой рисунок', () => {
		const ports = searchCatalog('', 'ports');
		expect(ports.map((i) => i.key)).toEqual(
			expect.arrayContaining([
				'hdmi',
				'usb-a',
				'usb-c',
				'rj45',
				'vga',
				'lightning',
				'jack',
				'sd',
				'magsafe'
			])
		);
		const paths = ports.map((i) => portShapes.get(i.icon));
		expect(paths.every(Boolean)).toBe(true);
		expect(new Set(paths).size).toBe(paths.length);
		expect(searchCatalog('hdmi', 'functions')).toEqual([]);
	});
});
