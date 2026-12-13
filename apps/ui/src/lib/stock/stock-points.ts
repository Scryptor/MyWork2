import type { ServicePoint } from '$api/ServicePoint';
import type { StockItem } from '$api/StockItem';
import { countLabel } from '#lib/format/index.js';
import { ru } from '#lib/i18n/ru.js';
import { NO_POINT } from './map/racks.js';
import { balanceRows, placeCodes, pointName } from './places.js';
import type { StockView } from './view.js';

/** В остатках null означает «Без точки». Явный порог 0 отключает напоминание. */
export function stockAtPoint(item: StockItem, id: number | null) {
	const balance = balanceRows(item).find((b) => b.service_point_id === id);
	const quantity = balance?.quantity ?? 0;
	const threshold = balance?.restock_threshold ?? item.restock_threshold;
	return {
		quantity,
		unplaced: balance?.unplaced ?? 0,
		threshold,
		restock: quantity < threshold,
		places: item.places.filter((p) => (p.service_point_id ?? null) === id)
	};
}

export const pointFilterText = {
	all: 'Все точки',
	assign: 'Указать точку',
	saved: 'Остаткам назначена точка',
	ofTotal: (n: number | string, total: number) => `${n} из ${total}`
};

/** В адресе null означает весь склад. При фильтре показываем в строке местное
 * количество и местные ячейки. В карточке и подсказке видны все остатки. */
export function stockInView(
	item: StockItem,
	point: StockView['point'],
	points: readonly ServicePoint[]
) {
	const local = point !== null ? stockAtPoint(item, point === NO_POINT ? null : point) : null;
	const positive = balanceRows(item).filter((b) => b.quantity > 0);
	const details = positive
		.map((b) => {
			const labels = [pointName(points, b.service_point_id), ru.stock.pieces(b.quantity)];
			const cells = placeCodes(
				item.places.filter((p) => (p.service_point_id ?? null) === b.service_point_id)
			);
			if (cells) labels.push(cells);
			if (b.unplaced) labels.push(`${ru.stock.map.unplaced} — ${ru.stock.pieces(b.unplaced)}`);
			return labels.join(' · ');
		})
		.join('\n');
	const quantity = local?.quantity ?? item.quantity;
	let place = placeCodes(local?.places ?? item.places);
	if (local) {
		if (!place && quantity) place = ru.stock.map.unplaced;
	} else if (positive.length > 1) {
		const known = positive.filter((b) => b.service_point_id !== null).length;
		place = countLabel(known, ['точка', 'точки', 'точек']);
		if (known < positive.length) place += ' + ' + ru.stock.map.noPoint.toLowerCase();
	} else if (positive.length === 1) {
		const id = positive[0]!.service_point_id;
		if (id !== null) place = [pointName(points, id), place].filter(Boolean).join(' · ');
		else if (!place) place = ru.stock.map.noPoint;
	}
	return {
		quantity,
		restock: local?.restock ?? item.needs_restock,
		threshold: local?.threshold ?? item.restock_threshold,
		place,
		details,
		elsewhere: item.quantity - quantity
	};
}
