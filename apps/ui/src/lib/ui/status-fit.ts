/** Сначала резервируем выбранный статус, остальные берём по порядку из справочника. */
export function fitStatuses(
	widths: readonly number[],
	active: number,
	available: number,
	gap: number,
	moreWidth: (hidden: number) => number
): number[] {
	const n = widths.length;
	if (widths.reduce((sum, width) => sum + width, 0) + (n - 1) * gap <= available)
		return widths.map((_, i) => i);

	const shown: number[] = [];
	const selected = active >= 0 && active < n;
	let used = selected ? widths[active]! + gap : 0;
	for (const [i, width] of widths.entries()) {
		if (i === active) continue;
		const hidden = n - Number(selected) - shown.length - 1;
		if (used + width + gap + moreWidth(hidden) > available) break;
		shown.push(i);
		used += width + gap;
	}
	if (selected) shown.splice(active, 0, active);
	return shown;
}
