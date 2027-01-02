import type { AppSettings } from '$api/AppSettings';
import type { ClientPhone } from '$api/ClientPhone';
import type { OrderComment } from '$api/OrderComment';
import type { OrderListItem } from '$api/OrderListItem';
import type { Permission } from '$api/Permission';
import { getOrderStatusLink } from '#lib/api/context-menus.js';
import { getOrder, orderComments } from '#lib/api/orders.js';
import { formatDate, formatTime, parseLocalDateTime } from '#lib/format/date.js';
import { formatMoney } from '#lib/format/money.js';
import { formatPhone } from '#lib/format/phone.js';
import { canShowOrderColumn } from '#lib/orders/columns.js';
import {
	deviceOf,
	estimateText,
	handoffName,
	needsReview,
	orderColumnText,
	orderTotal,
	remaining
} from '#lib/orders/view.js';
import { getMenuClient } from './contacts.js';
import type { FieldValues } from './types.js';

export interface FieldOptions {
	permissions: readonly Permission[];
	pointName: (id: number) => string;
	status: string;
	firm: Pick<
		AppSettings,
		'firm_name' | 'firm_details' | 'firm_phone' | 'firm_legal_details' | 'status_url'
	>;
}
export function phoneList(phones: ClientPhone[]) {
	return phones
		.map((p) => [formatPhone(p.phone, p.country), p.note].filter(Boolean).join(' · '))
		.join('\n');
}
async function comments(id: number, all: boolean, signal: AbortSignal) {
	const records: OrderComment[] = [];
	let before: number | undefined;
	let total: number | undefined;
	do {
		const page = await orderComments(id, all ? 100 : 1, before, signal);
		signal.throwIfAborted();
		total ??= page.total;
		const last = page.items.at(-1)?.id;
		if (
			(before !== undefined && last !== undefined && last >= before) ||
			(!page.items.length && records.length < total)
		)
			throw new Error('Лента изменилась');
		records.push(...page.items);
		before = last;
	} while (all && records.length < total);
	return records;
}

const money = (value: number | null) => (value == null ? '' : formatMoney(value));
const flag = (checked: boolean) => (checked ? 'Да' : 'Нет');

export function orderFields(
	o: OrderListItem,
	{ permissions, pointName, status, firm }: FieldOptions
) {
	const allowed = (column: string) => canShowOrderColumn(column, permissions);
	const detail = (column: string) => {
		const value = orderColumnText(column, o, pointName);
		return value === '—' ? '' : value;
	};
	const time = parseLocalDateTime(o.received_at);
	const total = orderTotal(o);
	const estimate = estimateText(o, true);
	const balance = remaining(o, o.paid);
	const fields: FieldValues = {
		'заказ.номер': String(o.id),
		'заказ.номер_партнёра': o.partner_order_number ?? '',
		'заказ.штрихкод': o.barcode,
		'заказ.дата_приёма': formatDate(o.received_at),
		'заказ.время_приёма': time ? formatTime(time) : '',
		'заказ.дата_выдачи': o.issued_at ? formatDate(o.issued_at) : '',
		'заказ.приёмщик': o.received_by ? handoffName(o.received_by) : '',
		'заказ.выдал': o.issued_by ? handoffName(o.issued_by) : '',
		'заказ.статус': status,
		'заказ.мастер': o.master,
		'заказ.точка': o.service_point_id === null ? '' : pointName(o.service_point_id),
		'заказ.точка_выдачи': detail('pickup_point'),
		'заказ.устройство': deviceOf(o),
		'заказ.тип_устройства': o.device_type,
		'заказ.бренд': o.brand,
		'заказ.модель': o.model,
		'заказ.серийный_номер': o.serial,
		'заказ.неисправность': o.malfunction,
		'заказ.позвонить': flag(o.need_call),
		'заказ.заказать_запчасть': flag(o.need_parts),
		'заказ.цена_или_оценка':
			total !== null
				? 'Стоимость — ' + money(total)
				: estimate
					? 'Предварительная оценка — ' + estimate
					: '',
		'заказ.оценка': estimate,
		'заказ.стоимость': money(o.final_price),
		'заказ.скидка': money(o.discount),
		'заказ.срочность': money(o.urgency_fee),
		'заказ.к_оплате': money(total),
		'заказ.предоплата': money(o.prepayment),
		'заказ.оплачено': money(o.paid),
		'заказ.остаток':
			needsReview(o.settlement, balance) || balance === null || balance < 0 ? '' : money(balance),
		'заказ.расходы': detail('extra_costs'),
		'заказ.стоимость_запчастей': detail('parts_cost'),
		'заказ.себестоимость': detail('costs'),
		'заказ.дней_в_ремонте': detail('repair_days'),
		'заказ.дней_в_статусе': detail('status_days'),
		'заказ.дата_предоплаты': detail('prepaid_on'),
		'заказ.дата_платежа': detail('last_payment_on'),
		'заказ.способ_оплаты': detail('payment_method'),
		'заказ.изменён': detail('updated_at'),
		'заказ.запчасть_клиента': detail('client_part'),
		'клиент.фио': o.client_name,
		'клиент.телефон': formatPhone(o.client_phone, o.client_phone_country),
		'клиент.номер': String(o.client_id),
		'клиент.чёрный_список': flag(o.client_blacklisted),
		'фирма.название': firm.firm_name,
		'фирма.адрес': firm.firm_details,
		'фирма.телефон': firm.firm_phone,
		'фирма.реквизиты': firm.firm_legal_details
	};
	const lazy = [
		'заказ.пароль',
		'заказ.графический_ключ',
		'заказ.последний_комментарий',
		'заказ.комментарии',
		'клиент.телефоны'
	];
	if (firm.status_url?.trim()) lazy.push('заказ.ссылка_статуса');
	if (allowed('profit')) {
		fields['заказ.прибыль'] = detail('profit');
		fields['заказ.начислено_мастеру'] = detail('master_pay');
	}
	if (allowed('storage')) fields['заказ.место'] = detail('storage');
	if (allowed('client_address')) {
		lazy.push('клиент.заметка');
		if (o.details) {
			fields['клиент.адрес'] = o.details.client_address ?? '';
			fields['клиент.источник'] = o.details.client_source ?? '';
		} else lazy.push('клиент.адрес', 'клиент.источник');
	}
	// Старые серверы не передают подробности в списке. Дочитываем их только для выбранного шаблона.
	const deviceKeys = {
		'заказ.цвет': 'color',
		'заказ.комплектность': 'completeness',
		'заказ.состояние': 'device_condition',
		'заказ.работы': 'work_done',
		'заказ.гарантия': 'warranty',
		'заказ.внутренний_комментарий': 'internal_comment'
	} as const;
	for (const [key, column] of Object.entries(deviceKeys)) {
		if (o.details) fields[key] = o.details[column];
		else lazy.push(key);
	}
	async function loadFields(keys: string[], signal: AbortSignal) {
		const values: FieldValues = {};
		if (keys.some((k) => !lazy.includes(k))) throw new Error('Поле недоступно');
		const wants = (k: string) => keys.includes(k);
		if (
			wants('заказ.пароль') ||
			wants('заказ.графический_ключ') ||
			keys.some((k) => Object.hasOwn(deviceKeys, k))
		) {
			const card = await getOrder(o.id, signal);
			if (card.id !== o.id || card.version !== o.version || card.deleted_at)
				throw new Error('Заказ изменён');
			if (wants('заказ.пароль')) values['заказ.пароль'] = card.device_password;
			if (wants('заказ.графический_ключ')) values['заказ.графический_ключ'] = card.device_pattern;
			for (const [key, column] of Object.entries(deviceKeys))
				if (wants(key)) values[key] = card[column];
		}
		if (keys.some((k) => k.startsWith('клиент.'))) {
			const client = await getMenuClient(o.client_id, signal);
			if (wants('клиент.телефоны')) values['клиент.телефоны'] = phoneList(client.phones);
			if (wants('клиент.заметка')) values['клиент.заметка'] = client.note ?? '';
			if (wants('клиент.адрес')) values['клиент.адрес'] = client.address ?? '';
			if (wants('клиент.источник')) values['клиент.источник'] = client.source ?? '';
		}
		if (wants('заказ.ссылка_статуса')) {
			const link = await getOrderStatusLink(o.id, signal);
			if (!link.url) throw new Error('Ссылка недоступна');
			values['заказ.ссылка_статуса'] = link.url;
		}
		const all = wants('заказ.комментарии');
		if (all || wants('заказ.последний_комментарий')) {
			const feed = await comments(o.id, all, signal);
			if (wants('заказ.последний_комментарий'))
				values['заказ.последний_комментарий'] = feed[0]?.body ?? '';
			if (all)
				values['заказ.комментарии'] = feed
					.reverse()
					.map((c) => [c.author_name, c.body].filter(Boolean).join(' — '))
					.join('\n');
		}
		return values;
	}
	return { fields, lazy, loadFields };
}
