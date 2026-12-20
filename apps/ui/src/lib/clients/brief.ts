import type { OrderListItem } from '$api/OrderListItem';
import type { StatusKind } from '$api/StatusKind';
import { formatDate } from '#lib/format/date.js';
import { formatMoney } from '#lib/format/money.js';
import { ru } from '#lib/i18n/ru.js';
import { orderTotal, settlementLabel } from '#lib/orders/view.js';

const t = ru.client.brief;

/**
 * The second line of a row where there is no hover (a phone, a touch screen): «2 500 ₽ · выдан
 * 12.11.2026», what of it there is; an order back in work after its issue says «выдавался», its badge
 * tells the status.
 */
export function phoneLine(o: OrderListItem, kind: StatusKind | undefined): string {
	const issued =
		o.issued_at === null || o.settlement?.kind === 'buyout'
			? ''
			: kind === 'issued'
				? t.issuedShort(formatDate(o.issued_at))
				: t.issuedBeforeShort(formatDate(o.issued_at));
	const total = orderTotal(o);
	return [total === null ? '' : formatMoney(total), settlementLabel(o), issued]
		.filter(Boolean)
		.join(' · ');
}
