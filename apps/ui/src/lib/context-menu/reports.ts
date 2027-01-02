import type { Commands, RowContext } from './types.js';

/** Текст видимой строки с разделителями для вставки в таблицу. */
export function lineText(row: HTMLElement) {
	const cells = row.querySelectorAll<HTMLElement>(
		':scope > th,:scope > td,:scope > [data-report-cell]'
	);
	const visible = (el: HTMLElement) => (el.innerText ?? el.textContent ?? '').trim();
	if (!cells.length) return visible(row);
	return Array.from(cells, visible).join('\t');
}

export function reportMenu(
	target: Element,
	commands: Commands = {},
	current?: () => boolean
): RowContext | null {
	const anchor = target.closest<HTMLElement>('tr,li,[data-report-row]');
	if (!anchor) return null;
	const line = lineText(anchor);
	return {
		section: 'reports',
		commands,
		anchor,
		fields: { 'отчёт.строка': line },
		valid: () => current?.() !== false && lineText(anchor) === line
	};
}
