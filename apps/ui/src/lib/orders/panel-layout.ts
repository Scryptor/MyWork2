import { BAND_LIMITS } from '#lib/design/breakpoints.js';

/** Размеры в пикселях при масштабе 100 %. Слева по возможности оставляем меню и начало строки заказа. */
export function orderPanelLayout(viewport: number, expanded: boolean) {
	const width =
		expanded || viewport < BAND_LIMITS.xs
			? viewport
			: Math.min(1440, Math.floor(viewport * 0.65), Math.max(448, viewport - 620));
	const columns = width >= 1180 ? 3 : width >= 736 ? 2 : 1;
	return { width, columns } as const;
}
