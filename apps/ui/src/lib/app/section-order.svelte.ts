import { readStorage, removeStorage, writeStorage } from '#lib/design/storage.js';
import type { app } from './context.svelte.js';
import { programSections } from './sections.js';

const key = 'mw.sidebarOrder';
const defaults = programSections(() => true, true, true).map((item) => item.id);
type Access = Pick<typeof app, 'can' | 'cashSupported' | 'labelsEnabled'>;

function parseOrder(raw: string | null): string[] {
	if (!raw) return defaults;
	try {
		const ids: unknown = JSON.parse(raw);
		if (Array.isArray(ids)) {
			const known = ids.filter(
				(id): id is string => typeof id === 'string' && defaults.includes(id)
			);
			return [...new Set([...known, ...defaults])];
		}
	} catch {
		// Повреждённая настройка не должна мешать открытию программы.
	}
	return defaults;
}

export function createSectionOrder() {
	let order = $state.raw(parseOrder(readStorage(key)));

	return {
		get isDefault() {
			return defaults.every((id, index) => order[index] === id);
		},
		items(access: Access) {
			const visible = programSections(
				(p) => access.can(p),
				access.cashSupported,
				access.labelsEnabled
			);
			return visible.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
		},
		move(items: { id: string }[], index: number, direction: -1 | 1) {
			const current = items[index];
			const next = items[index + direction];
			if (!current || !next) return;
			// Меняем местами только два доступных раздела. Остальные сохраняют свои позиции.
			order = order.map((id) => (id === current.id ? next.id : id === next.id ? current.id : id));
			writeStorage(key, JSON.stringify(order));
		},
		reset() {
			order = defaults;
			removeStorage(key);
		}
	};
}

export const sectionOrder = createSectionOrder();
