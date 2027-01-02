// @vitest-environment node
import { describe, expect, it, vi } from 'vitest';
import { parseProfile, resolveMenu, type MenuEntry, type RowContext } from './model.js';
import { renderTemplate } from './templates.js';

const row: RowContext = {
	section: 'orders',
	fields: { 'заказ.номер': '23', 'заказ.устройство': 'Планшет', 'заказ.мастер': '' },
	commands: { open: { run: vi.fn() } }
};
const copy = vi.fn();
const setup = vi.fn();
const orderMenu = (entries: MenuEntry[]) => resolveMenu(row, entries, { copy, setup });
const profile = (entries: unknown[]) =>
	JSON.stringify({ version: 1, sections: { orders: entries } });
const number: MenuEntry = {
	kind: 'text',
	label: 'Номер',
	template: '№ {заказ.номер}',
	shortcut: 'Alt+8'
};

it('выводит текст ровно один раз и отличает пустые строки от нулевых сумм', () => {
	expect(
		renderTemplate(
			'Акт № {заказ.номер}\n{заказ.неисправность}\nКлюч {заказ.пароль}\nЦена {заказ.стоимость}',
			{
				'заказ.номер': '23',
				'заказ.неисправность': 'кавычки «{заказ.пароль}»\nі другий рядок',
				'заказ.пароль': '',
				'заказ.стоимость': '0 ₽'
			},
			true
		)
	).toBe('Акт № 23\nкавычки «{заказ.пароль}»\nі другий рядок\nЦена 0 ₽');
	expect(
		renderTemplate(
			'Модель {заказ.модель}\nСумма {заказ.стоимость}',
			{ 'заказ.модель': 'Тест', 'заказ.стоимость': '' },
			false
		)
	).toBe('Модель Тест\nСумма');
});

it('не выводит недоступные команды, чужие поля, пустые группы и разделители по краям', () => {
	const items = orderMenu([
		{ kind: 'separator' },
		{ kind: 'group', label: 'Лишнее', children: [{ kind: 'command', action: 'delete' }] },
		{ kind: 'command', action: 'open' },
		{ kind: 'text', label: 'Опасно', template: '{заказ.прибыль}' },
		{ kind: 'separator' },
		{ kind: 'separator' },
		number,
		{ kind: 'separator' }
	]);
	expect(items.map((i) => i.label)).toEqual(['Открыть заказ', undefined, 'Номер']);
	items.at(-1)?.run?.();
	expect(copy).toHaveBeenCalledWith(number);
});
it('показывает смешанный шаблон с пустым полем, скрывает его при отсутствии источника', () => {
	const entry: MenuEntry = { ...number, template: '№ {заказ.номер}\nМастер {заказ.мастер}' };
	expect(orderMenu([entry])).toHaveLength(1);
	const fields = { ...row.fields };
	Reflect.set(fields, 'заказ.мастер', undefined);
	expect(resolveMenu({ ...row, fields }, [entry], { copy })).toEqual([]);
});
it('импорт сохраняет пустые меню и названия, в том числе в подменю', () => {
	const entries = [
		{
			kind: 'group',
			label: 'Для работы',
			children: [number, { kind: 'command', action: 'open', label: 'Открыть' }]
		}
	];
	expect(parseProfile(profile(entries)).sections.orders).toEqual(entries);
	expect(parseProfile(profile([])).sections.orders).toEqual([]);
});
it('называет занятое сочетание и пункт вложенного меню при проверке перед записью', () => {
	const raw = profile([
		{
			kind: 'group',
			label: 'Карточка',
			children: [{ kind: 'command', action: 'open', shortcut: 'Alt+1' }]
		}
	]);
	expect(parseProfile(raw, false).sections.orders).toHaveLength(1);
	expect(() => parseProfile(raw)).toThrow(/(?:Alt\+|⌥)1.*Открыть заказ.*Заказы/);
});
describe('проверяет схему целиком до применения', () => {
	it.each([
		'{}',
		'[]',
		'{"version":1,"sections":{"__proto__":[]}}',
		profile([{ kind: 'command', action: '__proto__' }]),
		profile([{ kind: 'command', action: 'constructor' }]),
		profile([{ kind: 'command', action: 'jump', url: 'file:///tmp' }]),
		profile([{ ...number, template: '{заказ.нет_такого}' }]),
		profile([{ ...number, shortcut: 'Mod+C' }]),
		profile([number, number]),
		profile([{ ...number, when: 'нет' }]),
		profile([
			{
				kind: 'group',
				label: '1',
				children: [
					{
						kind: 'group',
						label: '2',
						children: [{ kind: 'group', label: '3', children: [number] }]
					}
				]
			}
		]),
		profile([{ ...number, label: ' ' }]),
		profile([{ ...number, preview: 'false' }]),
		profile([{ ...number, icon: 'nope' }])
	])('отклоняет %s', (raw) => expect(() => parseProfile(raw)).toThrow());
});

it('все поставляемые меню проходят те же проверки, что импорт, а в исходном сообщении нет паролей и комментариев', async () => {
	const { defaults } = await import('./catalog.js');
	expect(parseProfile(JSON.stringify({ version: 1, sections: defaults })).sections).toEqual(
		defaults
	);
	const first = defaults.orders.find((e) => e.kind === 'text');
	expect(first?.label).toBe('Скопировать для клиента');
	expect(first?.template).not.toMatch(/пароль|графический_ключ|комментар/);
});
it('сочетания проверяются и в подменю, недоступное условие не выполняет действие', () => {
	expect(() =>
		parseProfile(profile([number, { kind: 'group', label: 'Ещё', children: [number] }]))
	).toThrow();
	expect(orderMenu([{ ...number, when: 'ready' }])).toEqual([]);
});
