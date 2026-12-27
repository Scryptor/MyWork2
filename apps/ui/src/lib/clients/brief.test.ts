// @vitest-environment node
import { settlement } from '#lib/orders/payments.test-helper.js';
import { describe, expect, it } from 'vitest';
import { item } from '#lib/app/fixtures.test-helper.js';
import { formatDate } from '#lib/format/date.js';
import { phoneLine } from './brief.js';

// formatMoney: a narrow no-break space between the groups, a no-break space before the symbol.
const rub = (text: string) => text.replace(' ', ' ') + ' ₽';

const issued = item(41, {
	brand: 'Samsung',
	model: 'Galaxy A52',
	malfunction: 'Не включается\nпосле падения',
	received_at: '2026-11-02T10:24:00',
	issued_at: '2026-11-12T16:05:00',
	final_price: 250000,
	discount: 20000,
	prepayment: 0
});

describe('phoneLine', () => {
	it('итог на телефоне учитывает срочность и скидку, платежи его не уменьшают', () => {
		const o = { ...issued, urgency_fee: 35000, prepayment: 50000, paid: 100000 };
		expect(phoneLine(o, 'issued')).toBe(rub('2 650') + ' · выдан ' + formatDate(o.issued_at!));
	});

	it('the total and the day it was issued', () => {
		expect(phoneLine(issued, 'issued')).toBe(
			rub('2 300') + ' · выдан ' + formatDate(issued.issued_at!)
		);
	});

	it('back in work after it was issued: «выдавался», beside the badge of its status', () => {
		expect(phoneLine(issued, 'open')).toBe(
			rub('2 300') + ' · выдавался ' + formatDate(issued.issued_at!)
		);
		expect(phoneLine(issued, undefined)).toBe(
			rub('2 300') + ' · выдавался ' + formatDate(issued.issued_at!)
		);
	});

	it('only what there is: no total, not issued, nothing', () => {
		expect(phoneLine({ ...issued, final_price: null }, 'issued')).toBe(
			'выдан ' + formatDate(issued.issued_at!)
		);
		expect(phoneLine({ ...issued, issued_at: null }, 'ready')).toBe(rub('2 300'));
		expect(phoneLine({ ...issued, final_price: null, issued_at: null }, 'open')).toBe('');
	});
});

it('долг на телефоне сохраняет прежнюю выручку отдельно от остатка', () => {
	const row = {
		...issued,
		paid: 30_000,
		settlement: settlement('verified_history', { verified_debt: 80_000 })
	};
	expect(phoneLine(row, 'issued')).toContain('Долг ' + rub('500'));
});
