import type { Status } from '$api/Status';
import { actionLabels, defaults } from './catalog.js';
import { MAX_MENU_DEPTH } from './model.js';
import { presets } from './templates.js';
import {
	sectionNames,
	type MenuEntry,
	type MenuProfile,
	type MenuSection,
	type TextEntry
} from './types.js';

export const sectionOptions = (Object.keys(sectionNames) as MenuSection[]).map((value) => ({
	value,
	label: sectionNames[value]
}));
export function menuDraft(profile: MenuProfile) {
	return {
		items: structuredClone({ ...defaults, ...profile.sections }),
		custom: Object.keys(profile.sections) as MenuSection[]
	};
}

// Не сбрасываем явно настроенные разделы, даже если в этой версии они совпадают со стандартными.
export function menuProfile({ items, custom }: ReturnType<typeof menuDraft>): MenuProfile {
	const sections: MenuProfile['sections'] = {};
	for (const { value } of sectionOptions) {
		if (custom.includes(value) || JSON.stringify(items[value]) !== JSON.stringify(defaults[value]))
			sections[value] = items[value];
	}
	return { version: 1, sections };
}

export function editorActions(section: MenuSection, statuses: Status[]) {
	const labels = actionLabels(section);
	if (section === 'orders') {
		for (const status of statuses
			.filter((s) => !s.archived)
			.sort((a, b) => a.sort_order - b.sort_order)) {
			labels['status:' + status.id] = 'Статус «' + status.name + '»';
		}
	}
	return labels;
}

export function entryName(entry: MenuEntry, labels: Record<string, string>) {
	if (entry.kind === 'separator') return 'Разделитель';
	if (entry.label?.trim()) return entry.label;
	if (entry.kind === 'command')
		return labels[entry.action] ?? 'Недоступный статус № ' + entry.action.slice('status:'.length);
	return 'Без названия';
}

export function walkEntries(items: MenuEntry[]): MenuEntry[] {
	return items.flatMap((item) =>
		item.kind === 'group' ? [item, ...walkEntries(item.children)] : [item]
	);
}

export function templateOptions(section: MenuSection) {
	const examples = new Set<TextEntry>(presets[section]);
	for (const entry of walkEntries(defaults[section]))
		if (entry.kind === 'text') examples.add(entry);
	return [...examples];
}

export type MenuLevel = { items: MenuEntry[]; path: MenuEntry[] };
export function menuLevels(items: MenuEntry[], path: MenuEntry[] = []): MenuLevel[] {
	return [
		{ items, path },
		...items.flatMap((item) =>
			item.kind === 'group' ? menuLevels(item.children, [...path, item]) : []
		)
	];
}

// При переносе группы учитываем всю её глубину и исключаем её собственные подменю.
export function destinations(levels: MenuLevel[], entry: MenuEntry) {
	const height =
		entry.kind === 'group'
			? Math.max(...menuLevels(entry.children).map((level) => level.path.length)) + 1
			: 0;
	return levels
		.filter(({ path }) => !path.includes(entry) && path.length + height <= MAX_MENU_DEPTH)
		.map(({ items, path }, value) => ({
			value,
			items,
			label: path.length
				? path.map((group) => (group.kind === 'group' && group.label) || 'Без названия').join(' / ')
				: 'Основное меню'
		}));
}
