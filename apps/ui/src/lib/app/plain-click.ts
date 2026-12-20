/** Обычный переход. Щелчки с модификаторами обрабатывает браузер. */
export function plainClick(e: MouseEvent): boolean {
	return e.button === 0 && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey;
}
