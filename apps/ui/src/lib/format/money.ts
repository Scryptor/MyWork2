import type { PriceAdjustment } from '$api/PriceAdjustment';
import { currencySymbol } from './currency.svelte.js';
import { groupDigits } from './digits.js';

export const MAX_MONEY_KOPECKS = 99_999_999_999;

const NBSP = ' ';

/** `currency` is the symbol of the settings unless given; `null` is a bare number. */
export function formatMoney(kopecks: number, opts?: { currency?: string | null }): string {
	const currency = opts?.currency === undefined ? currencySymbol() : opts.currency;
	const negative = kopecks < 0;
	const abs = Math.abs(Math.trunc(kopecks));
	const whole = Math.floor(abs / 100);
	const frac = abs % 100;
	let text = groupDigits(String(whole));
	if (frac !== 0) text += ',' + String(frac).padStart(2, '0');
	if (negative) text = '−' + text;
	return currency ? text + NBSP + currency : text;
}

export function parseMoney(input: string): number | null {
	const s = input.replace(/\s/g, ''); // \s covers NBSP and NNBSP
	const m = /^(\d+)(?:[.,](\d{1,2}))?$/.exec(s);
	if (!m) return null;
	const whole = Number(m[1]);
	if (!Number.isSafeInteger(whole) || whole > MAX_MONEY_KOPECKS) return null;
	const frac = Number((m[2] ?? '').padEnd(2, '0') || '0');
	const kopecks = whole * 100 + frac;
	return kopecks > MAX_MONEY_KOPECKS ? null : kopecks;
}

/** Обе доли считаем от исходной цены в копейках. Округление совпадает с PriceAdjustment::resolve. */
export function adjustmentAmount(rule: PriceAdjustment, price: number | null): number {
	if ('amount' in rule) return rule.amount;
	return Number((BigInt(price ?? 0) * BigInt(rule.percent_bps) + 5000n) / 10000n);
}

export function maxAdjustmentBps(urgency: boolean): number {
	return urgency ? 2_147_483_647 : 10_000;
}

/** При смене единиц не даём автосохранению затереть ненулевую скидку или наценку нулём. */
export function convertAdjustment(
	rule: PriceAdjustment,
	price: number | null,
	urgency: boolean
): PriceAdjustment | null {
	const percent = 'percent_bps' in rule;
	if (percent && rule.percent_bps === 0) return { amount: 0 };
	if (!percent && rule.amount === 0) return { percent_bps: 0 };
	if (price === null || price <= 0) return null;

	// После округления обе единицы должны оставаться доступными.
	const amount = adjustmentAmount(rule, price);
	if (amount <= 0 || amount > MAX_MONEY_KOPECKS || (!urgency && amount > price)) return null;
	const base = BigInt(price);
	const bps = Number((BigInt(amount) * 10_000n + base / 2n) / base);
	if (bps <= 0 || bps > maxAdjustmentBps(urgency)) return null;
	if (percent) return { amount };
	const rate = { percent_bps: bps };
	return adjustmentAmount(rate, price) <= MAX_MONEY_KOPECKS ? rate : null;
}

export function adjustmentText(rule: PriceAdjustment): string {
	return 'amount' in rule
		? formatMoney(rule.amount)
		: formatMoney(rule.percent_bps, { currency: '%' });
}
