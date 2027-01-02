import {
	forCustomer,
	forTechnician,
	readyMessage,
	forSupplier,
	forPurchase,
	debtMessage,
	textEntry
} from './templates.js';
import type { MenuEntry, MenuIcon, MenuSection } from './types.js';
export { fields } from './fields.js';

const common = {
	cell: 'Скопировать значение ячейки',
	selection: 'Скопировать выделенное',
	setup: 'Настроить меню…'
};
const contact = {
	phone: 'Скопировать телефон',
	call: 'Позвонить',
	orders: 'Все заказы клиента',
	devices: 'Устройства клиента',
	intake: 'Принять новое устройство…'
};
export const commands: Record<MenuSection, Record<string, string>> = {
	orders: {
		open: 'Открыть заказ',
		card: 'Открыть полную карточку',
		related: 'Фильтр по ячейке',
		client: 'Открыть карточку клиента',
		...contact,
		history: 'История устройства',
		status: 'Сменить статус',
		assign: 'Назначить мастера',
		take: 'Взять себе',
		marks: 'Отметки',
		callFlag: 'Отметка «Позвонить»',
		partsFlag: 'Отметка «Заказать запчасть»',
		comment: 'Добавить комментарий…',
		parts: 'Добавить запчасть…',
		prepay: 'Внести предоплату…',
		pay: 'Принять оплату…',
		issue: 'Выдать…',
		again: 'Принять повторно…',
		warranty: 'Принять по гарантии…',
		resume: 'Вернуть в работу…',
		print: 'Печать',
		statusLink: 'Скопировать ссылку на статус',
		delete: 'Удалить заказ…'
	},
	clients: {
		open: 'Открыть карточку',
		...contact,
		last: 'Последний заказ',
		similar: 'Найти похожих'
	},
	stock: {
		open: 'Открыть позицию',
		duplicate: 'Создать копию позиции…',
		balance: 'Изменить остаток…',
		transfer: 'Переместить…',
		map: 'Показать на карте',
		history: 'История движения',
		compatibility: 'Совместимость',
		offers: 'Предложения поставщиков',
		label: 'Печать этикетки…'
	},
	cells: { open: 'Открыть ячейку', put: 'Положить сюда…', print: 'Напечатать наклейку ячейки…' },
	deleted: { open: 'Сведения о позиции', restore: 'Восстановить…' },
	cash: {
		order: 'Открыть связанный заказ',
		employee: 'Операции сотрудника',
		refund: 'Вернуть деньги…',
		reverse: 'Отменить операцию…'
	},
	cashSummary: { journal: 'Показать в журнале' },
	reports: {
		order: 'Открыть заказ',
		client: 'Открыть клиента',
		details: 'Показать расшифровку',
		stock: 'Открыть позицию'
	},
	debts: {
		order: 'Открыть заказ',
		client: 'Открыть клиента',
		phone: 'Скопировать телефон',
		pay: 'Принять оплату…'
	},
	assignments: {
		open: 'Открыть поручение',
		complete: 'Отметить выполненным',
		reopen: 'Вернуть в работу',
		steps: 'Показать шаги',
		duplicate: 'Создать похожее поручение…'
	},
	templates: {
		open: 'Открыть',
		duplicate: 'Создать копию…',
		rename: 'Переименовать…',
		print: 'Перейти к печати…',
		remove: 'Удалить…'
	},
	jobs: { repeat: 'Повторить печать…', resume: 'Продолжить', cancel: 'Снять с печати…' },
	dictionaries: {
		edit: 'Изменить…',
		duplicate: 'Создать копию…',
		orders: 'Показать заказы',
		archive: 'В архив…',
		restore: 'Восстановить…'
	},
	headers: {
		ascending: 'По возрастанию',
		descending: 'По убыванию',
		hide: 'Скрыть столбец',
		resetWidth: 'Сбросить ширину',
		columns: 'Настроить колонки…'
	}
};
export function actionLabels(section: MenuSection): Record<string, string> {
	return { ...commands[section], ...common };
}
export const conditions: Partial<Record<MenuSection, Record<string, string>>> = {
	orders: {
		active: 'В работе',
		ready: 'Готов к выдаче',
		issued: 'Выдан',
		free: 'Без мастера',
		debt: 'Есть долг',
		phone: 'Есть телефон',
		warranty: 'Гарантийный заказ',
		parts: 'Нужны запчасти',
		call: 'Нужно позвонить'
	},
	clients: { phone: 'Есть телефон', orders: 'Есть заказы', blacklisted: 'В чёрном списке' },
	stock: { available: 'Есть в наличии', restock: 'Нужно докупить', placed: 'В ячейке' },
	cash: { order: 'Связано с заказом' },
	debts: { debt: 'Подтверждён долг', review: 'Требует сверки' },
	assignments: { done: 'Выполнено', pending: 'Не завершено', urgent: 'Срочное' },
	jobs: { mine: 'Своё задание' }
};

const defaultIcons: Record<string, MenuIcon> = {
	open: 'open',
	card: 'open',
	order: 'open',
	client: 'client',
	phone: 'phone',
	call: 'phone',
	history: 'history',
	status: 'status',
	comment: 'message',
	pay: 'payment',
	prepay: 'payment',
	print: 'print',
	issue: 'check',
	label: 'print',
	intake: 'add',
	edit: 'edit',
	take: 'client',
	assign: 'client',
	marks: 'star',
	parts: 'box',
	again: 'add',
	warranty: 'tools',
	resume: 'arrow',
	refund: 'payment',
	reverse: 'history',
	employee: 'client',
	details: 'open',
	journal: 'arrow',
	complete: 'check',
	reopen: 'history',
	rename: 'edit',
	repeat: 'print',
	setup: 'settings',
	delete: 'remove',
	remove: 'remove',
	duplicate: 'copy',
	cell: 'copy',
	selection: 'copy',
	related: 'arrow'
};
export const command = (action: string): MenuEntry => ({
	kind: 'command',
	action,
	...(defaultIcons[action] ? { icon: defaultIcons[action] } : {})
});
function list(...items: (string | MenuEntry)[]): MenuEntry[] {
	return items.map((x) =>
		typeof x === 'string' ? (x === '-' ? { kind: 'separator' } : command(x)) : x
	);
}
function standard(...items: (string | MenuEntry)[]) {
	return list('selection', 'cell', ...items, '-', 'setup');
}
const field = (label: string, key: string) => textEntry(label, '{' + key + '}');
const copyOrder: MenuEntry = {
	kind: 'group',
	label: 'Скопировать',
	icon: 'copy',
	children: list(
		field('Номер заказа', 'заказ.номер'),
		field('Номер заказа партнёра', 'заказ.номер_партнёра'),
		field('ФИО клиента', 'клиент.фио'),
		'phone',
		field('Устройство', 'заказ.устройство'),
		field('Серийный номер / IMEI', 'заказ.серийный_номер'),
		field('Неисправность', 'заказ.неисправность'),
		field('Выполненные работы', 'заказ.работы'),
		field('Стоимость ремонта', 'заказ.стоимость'),
		field('Остаток к оплате', 'заказ.остаток'),
		'statusLink',
		forSupplier
	)
};
const customer: MenuEntry = {
	kind: 'group',
	label: 'Клиент',
	icon: 'client',
	children: list('client', 'orders', 'devices', 'intake', 'call')
};
const article = field('Скопировать артикул', 'склад.артикул');
const name = field('Скопировать наименование', 'склад.наименование');
export const defaults: Record<MenuSection, MenuEntry[]> = {
	orders: standard(
		'related',
		'-',
		'open',
		'card',
		'-',
		forCustomer,
		forTechnician,
		readyMessage,
		copyOrder,
		'-',
		customer,
		'history',
		'-',
		'status',
		'take',
		'assign',
		'marks',
		'comment',
		'parts',
		'-',
		'prepay',
		'pay',
		'issue',
		'again',
		'warranty',
		'resume',
		'print'
	),
	clients: standard(
		'-',
		'open',
		'intake',
		'-',
		'phone',
		field('Скопировать ФИО', 'клиент.фио'),
		textEntry('Скопировать контакты', '{клиент.фио}\n{клиент.телефоны}\n{клиент.адрес}'),
		'-',
		'orders',
		'devices',
		'last',
		'similar',
		'call'
	),
	stock: standard(
		'-',
		'open',
		'duplicate',
		'-',
		article,
		name,
		forPurchase,
		'-',
		'balance',
		'transfer',
		'map',
		'history',
		'-',
		'compatibility',
		'offers',
		'label'
	),
	cells: standard(
		'-',
		'open',
		field('Скопировать адрес ячейки', 'ячейка.адрес'),
		field('Скопировать содержимое', 'ячейка.содержимое'),
		'-',
		'put',
		'print'
	),
	deleted: standard('-', 'open', article, name, 'restore'),
	cash: standard(
		'-',
		'order',
		field('Скопировать сумму', 'касса.сумма'),
		textEntry(
			'Скопировать данные операции',
			'№ {касса.номер} · {касса.дата}\n{касса.вид} · {касса.сумма}\n{касса.статья}\n{касса.контрагент}\n{касса.примечание}'
		),
		'employee',
		'-',
		'refund',
		'reverse'
	),
	cashSummary: standard('journal', field('Скопировать строку', 'сводка.строка')),
	reports: standard(
		'order',
		'client',
		'stock',
		'details',
		field('Скопировать строку', 'отчёт.строка')
	),
	debts: standard(
		'order',
		'client',
		'phone',
		field('Скопировать строку', 'отчёт.строка'),
		field('Скопировать сумму долга', 'долг.сумма'),
		debtMessage,
		'pay'
	),
	assignments: standard(
		'open',
		textEntry(
			'Скопировать текст',
			'{поручение.тема}\n{поручение.шаги}\n{поручение.заметка}\nСрок — {поручение.срок}'
		),
		'complete',
		'reopen',
		'steps',
		'duplicate'
	),
	templates: standard('open', 'duplicate', 'rename', 'print', '-', 'remove'),
	jobs: standard('repeat', 'resume', 'cancel'),
	dictionaries: standard(
		field('Скопировать значение', 'справочник.значение'),
		'edit',
		'duplicate',
		'orders',
		'archive',
		'restore'
	),
	headers: list('ascending', 'descending', '-', 'hide', 'resetWidth', 'columns', '-', 'setup')
};
