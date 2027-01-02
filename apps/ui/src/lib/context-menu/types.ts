import type { StatusHue } from '#lib/design/status-colors.js';

export const sectionNames = {
	orders: 'Заказы',
	clients: 'Клиенты',
	stock: 'Склад · Список',
	cells: 'Склад · Карта',
	deleted: 'Склад · Удалённые',
	cash: 'Касса · Журнал',
	cashSummary: 'Касса · Сводки',
	reports: 'Отчёты',
	debts: 'Отчёты · Долги',
	assignments: 'Поручения',
	templates: 'Этикетки · Шаблоны',
	jobs: 'Этикетки · История',
	dictionaries: 'Справочники',
	headers: 'Заголовки таблиц'
} as const;
export type MenuSection = keyof typeof sectionNames;
export const iconNames = {
	open: 'Открыть',
	copy: 'Копировать',
	client: 'Клиент',
	message: 'Сообщение',
	phone: 'Телефон',
	tools: 'Ремонт',
	print: 'Печать',
	status: 'Статус',
	payment: 'Оплата',
	history: 'История',
	add: 'Добавить',
	edit: 'Изменить',
	arrow: 'Переход',
	star: 'Звезда',
	check: 'Отметка',
	box: 'Склад',
	settings: 'Настройки',
	remove: 'Удаление',
	none: 'Без значка'
} as const;
export type MenuIcon = keyof typeof iconNames;
type EntryOptions = { icon?: MenuIcon; when?: string };
export type TextEntry = EntryOptions & {
	kind: 'text';
	label: string;
	template: string;
	omitEmpty?: boolean;
	preview?: boolean;
	shortcut?: string;
};
export type MenuEntry =
	| { kind: 'separator' }
	| (EntryOptions & { kind: 'command'; action: string; label?: string; shortcut?: string })
	| TextEntry
	| (EntryOptions & { kind: 'group'; label: string; children: MenuEntry[] });
export interface MenuProfile {
	version: 1;
	sections: Partial<Record<MenuSection, MenuEntry[]>>;
}
export type FieldValues = Record<string, string>;
export interface MenuCommand {
	run?: () => unknown;
	/** Встроенная команда копирования получает все проверки строки из окружения меню. */
	copy?: TextEntry;
	/** Запускается только при выборе. Единственный вариант можно выполнить сразу. */
	loadChoices?: (signal: AbortSignal, valid: () => boolean) => Promise<ResolvedItem[] | undefined>;
	children?: ResolvedItem[];
	checked?: boolean;
	danger?: boolean;
	disabled?: boolean;
	dot?: StatusHue;
	label?: string;
	icon?: MenuIcon;
}
export interface ResolvedItem extends MenuCommand {
	separator?: boolean;
	shortcut?: string;
}
export type Commands = Record<string, MenuCommand | false | undefined | null>;
/** Ни настройки, ни компонент меню не получают сами записи из БД. */
export interface RowContext {
	section: MenuSection;
	commands: Commands;
	fields: FieldValues;
	conditions?: string[];
	/** Дополнительные поля карточки загружаются только после выбора команды. */
	lazy?: string[];
	loadFields?: (keys: string[], signal: AbortSignal, requested?: string[]) => Promise<FieldValues>;
	/** Элемент строки в виртуальной таблице. */
	anchor?: HTMLElement;
	valid?: () => boolean;
}
