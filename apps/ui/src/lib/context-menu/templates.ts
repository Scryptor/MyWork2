import type { FieldValues, TextEntry, MenuSection } from './types.js';

/** Та же запись, что в шаблонах документов. Значения никогда не разбираются второй раз. */
const token = /\{([\p{L}\d_]+(?:\.[\p{L}\d_]+)*)\}/gu;
export function templateFields(template: string): string[] {
	return [...new Set(Array.from(template.matchAll(token), (m) => m[1]!))];
}
export function renderTemplate(template: string, fields: FieldValues, omitEmpty = true): string {
	const lines: string[] = [];
	for (const raw of template.split(/\r?\n/)) {
		let count = 0,
			filled = false;
		const line = raw.replace(token, (_, key: string) => {
			count++;
			const value = Object.hasOwn(fields, key) ? (fields[key] ?? '') : '';
			if (value.trim()) filled = true;
			return value;
		});
		if (omitEmpty && ((count > 0 && !filled) || !line.trim())) continue;
		lines.push((raw.startsWith('{') ? line.trimStart() : line).trimEnd());
	}
	return lines.join('\n').trim();
}

export function textEntry(
	label: string,
	template: string,
	options: Partial<Omit<TextEntry, 'kind' | 'label' | 'template'>> = {}
): TextEntry {
	return { kind: 'text', label, template, ...options };
}

export const forCustomer = textEntry(
	'Скопировать для клиента',
	[
		'Заказ № {заказ.номер}',
		'{заказ.тип_устройства}',
		'Дата приёма — {заказ.дата_приёма}',
		'Примечания приёмки — {заказ.состояние}',
		'{заказ.бренд} {заказ.модель}',
		'Неисправность со слов клиента — «{заказ.неисправность}»',
		'{заказ.работы}',
		'{заказ.цена_или_оценка}'
	].join('\n'),
	{ icon: 'message' }
);

export const forTechnician = textEntry(
	'Скопировать для мастера',
	[
		'№ {заказ.номер} · {заказ.устройство}',
		'Серийный номер / IMEI — {заказ.серийный_номер}',
		'Неисправность — {заказ.неисправность}',
		'Примечания — {заказ.состояние}',
		'{заказ.внутренний_комментарий}'
	].join('\n'),
	{ icon: 'tools' }
);

export const readyMessage = textEntry(
	'Сообщение о готовности',
	[
		'Здравствуйте! Ваше устройство готово к выдаче.',
		'№ {заказ.номер} · {заказ.устройство}',
		'Остаток к оплате — {заказ.остаток}',
		'Гарантия — {заказ.гарантия}',
		'{фирма.адрес}'
	].join('\n'),
	{ when: 'ready' }
);
export const forSupplier = textEntry(
	'Скопировать для поставщика',
	'{заказ.устройство}\nЦвет — {заказ.цвет}\n{заказ.неисправность}'
);
export const forPurchase = textEntry(
	'Скопировать для закупки',
	'{склад.наименование}\nАртикул — {склад.артикул}\n{склад.совместимость}'
);
export const debtMessage = textEntry(
	'Скопировать сообщение о долге',
	'Здравствуйте! По заказу № {заказ.номер} осталось оплатить {долг.сумма}.',
	{ when: 'debt', icon: 'message' }
);

export const presets: Partial<Record<MenuSection, TextEntry[]>> = {
	orders: [forCustomer, forTechnician, readyMessage, forSupplier],
	stock: [forPurchase],
	debts: [debtMessage]
};
