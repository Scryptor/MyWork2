import { shortcutHint, workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { actionLabels, conditions, fields } from './catalog.js';
import { renderTemplate, templateFields } from './templates.js';
import {
	iconNames,
	sectionNames,
	type MenuEntry,
	type MenuCommand,
	type MenuProfile,
	type MenuSection,
	type ResolvedItem,
	type RowContext,
	type TextEntry
} from './types.js';
export type * from './types.js';
export const PROFILE_LIMIT = 256 * 1024;
export const MAX_TEMPLATE_LENGTH = 16_384;
export const MAX_MENU_DEPTH = 2;
export const isSection = (key: string): key is MenuSection => Object.hasOwn(sectionNames, key);
export function defaultProfile(): MenuProfile {
	return { version: 1, sections: {} };
}
const invalid = 'Проверьте формат настроек контекстного меню.';
function requireValue(ok: unknown, message = invalid): asserts ok {
	if (!ok) throw new Error(message);
}
function object(value: unknown): value is Record<string, unknown> {
	return !!value && typeof value === 'object' && !Array.isArray(value);
}
function only(value: Record<string, unknown>, ...keys: string[]) {
	requireValue(Object.keys(value).every((k) => keys.includes(k)));
}
function nonempty(value: unknown, limit: number): value is string {
	return typeof value === 'string' && value.trim().length > 0 && value.length <= limit;
}
export function walkEntries(items: MenuEntry[]): MenuEntry[] {
	return items.flatMap((item) =>
		item.kind === 'group' ? [item, ...walkEntries(item.children)] : [item]
	);
}

/** При назначении клавиш проверяем выбранное сочетание, при открытии меню — весь профиль. */
export function menuShortcutConflict(profile: MenuProfile, candidate?: string) {
	for (const [section, entries] of Object.entries(profile.sections)) {
		if (!isSection(section)) continue;
		for (const entry of walkEntries(entries)) {
			if (!('shortcut' in entry) || !entry.shortcut) continue;
			const action = candidate === undefined ? workspaceKeys.actionFor(entry.shortcut) : undefined;
			if (!action && entry.shortcut !== candidate) continue;
			const label =
				entry.label?.trim() ||
				(entry.kind === 'command'
					? (actionLabels(section)[entry.action] ??
						'Статус № ' + entry.action.slice('status:'.length))
					: 'Без названия');
			const shortcut = shortcutHint(entry.shortcut).title;
			const item = `«${label}» в меню «${sectionNames[section]}»`;
			return {
				message: action
					? `Сочетание ${shortcut} для пункта ${item} занято действием «${ru.shortcuts[action]}». Измените сочетание перед сохранением.`
					: `Сочетание ${shortcut} занято пунктом ${item}.`
			};
		}
	}
}

function validateSection(section: MenuSection, items: unknown) {
	const shortcuts = new Set<string>();
	const labels = actionLabels(section);
	function verify(rows: unknown, depth: number) {
		requireValue(Array.isArray(rows) && depth <= MAX_MENU_DEPTH);
		for (const entry of rows) {
			requireValue(object(entry));
			if (entry.kind === 'separator') {
				only(entry, 'kind');
				continue;
			}
			const base = ['kind', 'label', 'icon', 'when'];
			if (entry.kind !== 'command' || entry.label !== undefined)
				requireValue(nonempty(entry.label, 100), 'Укажите название пункта длиной до 100 знаков.');
			if (entry.icon !== undefined)
				requireValue(typeof entry.icon === 'string' && Object.hasOwn(iconNames, entry.icon));
			if (entry.when !== undefined)
				requireValue(
					typeof entry.when === 'string' && Object.hasOwn(conditions[section] ?? {}, entry.when)
				);
			if (entry.kind === 'group') {
				only(entry, ...base, 'children');
				verify(entry.children, depth + 1);
				continue;
			}
			if (entry.shortcut !== undefined) {
				const key = entry.shortcut;
				requireValue(
					typeof key === 'string' &&
						workspaceKeys.acceptsMenuShortcut(key, false) &&
						!shortcuts.has(key),
					'Сочетание занято или недоступно. Выберите другое.'
				);
				shortcuts.add(key);
			}
			if (entry.kind === 'command') {
				only(entry, ...base, 'action', 'shortcut');
				requireValue(
					typeof entry.action === 'string' &&
						(Object.hasOwn(labels, entry.action) ||
							(section === 'orders' && /^status:[1-9]\d{0,14}$/.test(entry.action)))
				);
			} else {
				requireValue(entry.kind === 'text');
				only(entry, ...base, 'template', 'shortcut', 'preview', 'omitEmpty');
				requireValue(
					nonempty(entry.template, MAX_TEMPLATE_LENGTH),
					'Добавьте текст шаблона длиной до 16 384 знаков.'
				);
				for (const key of templateFields(entry.template)) {
					requireValue(
						Object.hasOwn(fields[section], key),
						'В шаблоне есть неизвестное поле. Проверьте раздел и названия полей.'
					);
				}
				for (const key of ['preview', 'omitEmpty'])
					requireValue(entry[key] === undefined || typeof entry[key] === 'boolean');
			}
		}
	}
	verify(items, 0);
}

/** Проверяем весь документ, включая подменю, до замены работающей настройки. */
export function parseProfile(raw: string, checkCurrent = true): MenuProfile {
	requireValue(
		new TextEncoder().encode(raw).length <= PROFILE_LIMIT,
		'Размер настроек превышает 256 КиБ.'
	);
	let data: unknown;
	try {
		data = JSON.parse(raw);
	} catch {
		throw new Error(invalid);
	}
	requireValue(object(data) && data.version === 1 && object(data.sections));
	only(data, 'version', 'sections');
	for (const [section, entries] of Object.entries(data.sections)) {
		requireValue(isSection(section));
		validateSection(section, entries);
	}
	const profile = data as unknown as MenuProfile;
	if (checkCurrent) {
		const issue = menuShortcutConflict(profile);
		if (issue) throw new Error(issue.message);
	}
	return profile;
}

export function compact(items: ResolvedItem[]): ResolvedItem[] {
	const out: ResolvedItem[] = [];
	for (const item of items) {
		if (item.separator) {
			if (out.length && !out.at(-1)?.separator) out.push(item);
		} else if (item.children) {
			const children = compact(item.children);
			if (children.length) out.push({ ...item, children });
		} else if (item.run || item.loadChoices) out.push(item);
	}
	if (out.at(-1)?.separator) out.pop();
	return out;
}

export function resolveMenu(
	row: RowContext,
	entries: MenuEntry[],
	handlers: { copy: (entry: TextEntry) => void; setup?: () => void }
): ResolvedItem[] {
	const labels = actionLabels(row.section);
	function resolve(entry: MenuEntry): ResolvedItem | null {
		if (entry.kind === 'separator') return { separator: true };
		if (entry.when && !row.conditions?.includes(entry.when)) return null;
		const icon = entry.icon;
		if (entry.kind === 'group')
			return {
				label: entry.label,
				icon,
				children: entry.children.map(resolve).filter((x) => x !== null)
			};
		const shortcut =
			entry.shortcut && workspaceKeys.acceptsMenuShortcut(entry.shortcut)
				? entry.shortcut
				: undefined;
		if (entry.kind === 'text') {
			const keys = templateFields(entry.template);
			if (
				keys.some(
					(k) =>
						!row.lazy?.includes(k) &&
						(!Object.hasOwn(row.fields, k) || typeof row.fields[k] !== 'string')
				)
			)
				return null;
			if (
				!keys.some((k) => row.lazy?.includes(k)) &&
				!renderTemplate(entry.template, row.fields, entry.omitEmpty)
			)
				return null;
			return {
				icon: icon ?? 'copy',
				label: entry.label,
				shortcut,
				run: () => handlers.copy(entry)
			};
		}
		if (entry.action === 'setup' && (row.commands.setup === false || !handlers.setup)) return null;
		const action: MenuCommand | null | false | undefined =
			entry.action === 'setup'
				? { run: handlers.setup }
				: Object.hasOwn(row.commands, entry.action)
					? row.commands[entry.action]
					: null;
		if (!action) return null;
		const copy = action.copy;
		return {
			...action,
			...(copy && { run: () => handlers.copy(copy) }),
			label: entry.label || action.label || labels[entry.action],
			icon: icon ?? action.icon,
			shortcut
		};
	}
	return compact(entries.map(resolve).filter((x) => x !== null));
}
