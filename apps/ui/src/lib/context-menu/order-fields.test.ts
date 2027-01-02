// @vitest-environment node
import { beforeEach, expect, it, vi } from 'vitest';
import type { Order } from '$api/Order';
import type { OrderListItem } from '$api/OrderListItem';
import { getOrder, orderComments } from '#lib/api/orders.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { makeOrders } from '#lib/demo/fake.js';
import { fields } from './catalog.js';
import { resolveMenu } from './model.js';
import { forCustomer, renderTemplate, textEntry } from './templates.js';
import { orderFields, type FieldOptions } from './order-fields.js';

vi.mock('#lib/api/orders.js', () => ({ getOrder: vi.fn(), orderComments: vi.fn() }));
beforeEach(() => vi.resetAllMocks());
const base = makeOrders(1)[0]!;
const row: OrderListItem = {
	...base,
	id: 133,
	received_at: '2026-11-27T15:40:00',
	issued_at: null,
	device_type: 'Ноутбук',
	brand: 'Маяк',
	model: 'Сова',
	malfunction: 'Тріск під час заряджання\nПеревірити {заказ.пароль}',
	final_price: 74000,
	discount: 1000,
	urgency_fee: 2000,
	paid: 1800,
	settlement: null,
	estimate_from: 42000,
	estimate_to: 55000,
	details: {
		...base.details,
		client_address: '',
		client_source: '',
		internal_comment: 'служебная запись',
		device_condition: 'Нет заглушки',
		work_done: 'Заменён разъём'
	}
};
const options: FieldOptions = {
	permissions: ['reports_view', 'clients_view', 'stock_view'],
	statusLinks: true,
	pointName: () => 'Роща',
	status: 'Диагностика',
	firm: {
		firm_name: 'Лад',
		firm_details: 'У пруда',
		firm_phone: '',
		firm_legal_details: '',
		status_url: 'https://example.test/'
	}
};
const client = (r: OrderListItem) =>
	renderTemplate(forCustomer.template, orderFields(r, options).fields);
const old = { ...row };
Reflect.deleteProperty(old, 'details');

it('не предлагает неполный текст с номером и недоступным полем старого сервера', () => {
	const source = orderFields(old, options);
	const menu = resolveMenu(
		{ section: 'orders', commands: {}, ...source },
		[
			'номер',
			'расходы',
			'себестоимость',
			'стоимость_запчастей',
			'дней_в_ремонте',
			'дней_в_статусе',
			'дата_предоплаты',
			'дата_платежа',
			'способ_оплаты',
			'прибыль',
			'начислено_мастеру',
			'место'
		].map((key) => textEntry(key, '№ {заказ.номер}\nЗначение {заказ.' + key + '}')),
		{ copy: vi.fn() }
	);
	expect(menu.map((entry) => entry.label)).toEqual(['номер', 'расходы']);
	expect(getOrder).not.toHaveBeenCalled();
});

it('для старого списка получает только запрошенные поля карточки, включая нулевые расходы', async () => {
	const signal = new AbortController().signal;
	const source = orderFields(old, options);
	vi.mocked(getOrder).mockResolvedValue(
		order(133, {
			version: row.version,
			extra_costs: 0,
			work_done: 'Замена разъёма',
			device_password: 'образец',
			pickup_point_id: 3,
			updated_at: '2026-11-28T08:13:00',
			client_part_info: { name: 'Разъём', pending: true }
		})
	);
	const extra = await source.loadFields(
		[
			'заказ.расходы',
			'заказ.работы',
			'заказ.изменён',
			'заказ.точка_выдачи',
			'заказ.запчасть_клиента',
			'заказ.гарантия'
		],
		signal
	);
	expect(extra).toEqual({
		'заказ.расходы': '0 ₽',
		'заказ.работы': 'Замена разъёма',
		'заказ.изменён': '28 ноября 2026, 08:13',
		'заказ.точка_выдачи': 'Роща',
		'заказ.запчасть_клиента': 'Клиент сам заказал · Разъём',
		'заказ.гарантия': ''
	});
	expect(
		renderTemplate('№ {заказ.номер}\nРасходы {заказ.расходы}\nГарантия {заказ.гарантия}', {
			...source.fields,
			...extra
		})
	).toBe('№ 133\nРасходы 0 ₽');
	expect(getOrder).toHaveBeenCalledExactlyOnceWith(133, signal);
});

it('при отсутствии запрошенного поля в самой карточке отклоняет весь запрос', async () => {
	const card = order(133, { version: row.version });
	Reflect.deleteProperty(card, 'extra_costs');
	vi.mocked(getOrder).mockResolvedValue(card);
	await expect(
		orderFields(old, options).loadFields(['заказ.расходы'], new AbortController().signal)
	).rejects.toThrow('Поле недоступно');
	expect(getOrder).toHaveBeenCalledOnce();
});

it('сообщение содержит принятую дату, состояние, оригинальный текст и итог с доплатой и скидкой', () => {
	expect(orderFields(row, options).fields['заказ.стоимость']).toBe('750 ₽');
	expect(client(row)).toBe(
		[
			'Заказ № 133',
			'Ноутбук',
			'Дата приёма — 27.11.2026',
			'Примечания приёмки — Нет заглушки',
			'Маяк Сова',
			'Неисправность со слов клиента — «Тріск під час заряджання\nПеревірити {заказ.пароль}»',
			'Заменён разъём',
			'Стоимость — 750 ₽'
		].join('\n')
	);
	expect(getOrder).not.toHaveBeenCalled();
	expect(orderComments).not.toHaveBeenCalled();
});
it('скрытые сервером поля клиента нельзя добавить к номеру заказа как пустые строки', () => {
	const details = { ...row.details, client_address: null, client_source: null };
	const source = orderFields({ ...row, details }, options);
	const menu = resolveMenu(
		{ section: 'orders', commands: {}, ...source },
		['адрес', 'источник'].map((key) => textEntry(key, '№ {заказ.номер}\n{клиент.' + key + '}')),
		{ copy: vi.fn() }
	);
	expect(menu).toEqual([]);
});
it('показывает ноль, затем диапазон оценки, не придумывает цену и не выводит пустые подписи', () => {
	expect(client({ ...row, final_price: 0, urgency_fee: 0 })).toContain('Стоимость — 0 ₽');
	expect(client({ ...row, final_price: null })).toContain('Предварительная оценка — 420–550 ₽');
	const text = client({
		...row,
		brand: '',
		malfunction: '',
		final_price: null,
		estimate_from: null,
		estimate_to: null,
		details: { ...row.details, device_condition: '', work_done: '' }
	});
	expect(text).toBe('Заказ № 133\nНоутбук\nДата приёма — 27.11.2026\nСова');
});
it('выбранные пароль, ключ и лента подгружаются один раз и в правильном порядке', async () => {
	const signal = new AbortController().signal;
	const source = orderFields(row, options);
	vi.mocked(getOrder).mockResolvedValue({
		...row,
		device_password: 'тест',
		device_pattern: '1258'
	} as unknown as Order);
	const comment = (id: number, body: string) => ({
		id,
		body,
		created_at: '2026-11-27T15:40:00',
		author_name: 'Мастер'
	});
	vi.mocked(orderComments)
		.mockResolvedValueOnce({ items: [comment(8, 'проверен')], total: 2 })
		.mockResolvedValueOnce({ items: [comment(2, 'принят')], total: 2 });
	const result = await source.loadFields(
		['заказ.пароль', 'заказ.графический_ключ', 'заказ.комментарии', 'заказ.последний_комментарий'],
		signal
	);
	expect(result).toMatchObject({
		'заказ.пароль': 'тест',
		'заказ.графический_ключ': '1258',
		'заказ.последний_комментарий': 'проверен'
	});
	expect(result['заказ.комментарии']).toMatch(/принят[\s\S]+проверен/);
	expect(getOrder).toHaveBeenCalledExactlyOnceWith(133, signal);
	expect(orderComments).toHaveBeenNthCalledWith(2, 133, expect.any(Number), 8, signal);
});
it('держит каталог согласованным с данными, скрывает закрытые поля и отключённые ссылки', () => {
	const source = orderFields(row, options);
	expect([...Object.keys(source.fields), ...source.lazy].sort()).toEqual(
		Object.keys(fields.orders).sort()
	);
	const limited = orderFields(row, {
		...options,
		permissions: [],
		firm: { ...options.firm, status_url: '' }
	});
	const names = [...Object.keys(limited.fields), ...limited.lazy];
	for (const hidden of [
		'заказ.прибыль',
		'заказ.начислено_мастеру',
		'заказ.место',
		'клиент.адрес',
		'клиент.заметка',
		'заказ.ссылка_статуса'
	])
		expect(names).not.toContain(hidden);
});
it('отклоняет ответ по уже изменённому заказу', async () => {
	vi.mocked(getOrder).mockResolvedValue({
		...row,
		version: row.version + 1,
		device_password: 'другой'
	} as unknown as Order);
	await expect(
		orderFields(row, options).loadFields(['заказ.пароль'], new AbortController().signal)
	).rejects.toThrow();
});
