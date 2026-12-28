import type { TacDevice } from '$api/TacDevice';
import type { SerialKind } from '$api/SerialKind';
import { normalizeSearch } from '#lib/format/search.js';

/** Допускаем последний дефис при наборе, пока не введены все 15 цифр. */
export function imeiDigits(value: string, kind: SerialKind | null = null): string {
	if (kind === 'sn') return '';
	const text = value.trim().replace(/[ \u00a0]/g, '');
	if (!/^\d+(?:-\d+)*-?$/.test(text)) return '';
	const digits = text.replaceAll('-', '');
	if (digits.length === 15 && text.endsWith('-')) return '';
	return digits.length >= 8 && digits.length <= 15 ? digits : '';
}

/** Алгоритм Луна. Пока ввод продолжается, предупреждение о контрольной цифре не нужно. */
export function wrongCheckDigit(digits: string): boolean {
	if (digits.length !== 15) return false;
	let sum = 0;
	for (let i = 0; i < digits.length; i++) {
		const n = Number(digits[i]) * (i % 2 === 1 ? 2 : 1);
		sum += n > 9 ? n - 9 : n;
	}
	return sum % 10 !== 0;
}

export function compareDevice(
	brand: string,
	model: string,
	device: Pick<TacDevice, 'brand' | 'model'>
) {
	const expected = normalizeSearch(device.brand);
	const b = normalizeSearch(brand);
	const m = normalizeSearch(model);
	const short = m.startsWith(expected + ' ') ? m.slice(expected.length + 1) : m;
	// «iPhone15» и «iPhone 15» равны, но «S24» и «S24+» — разные модели.
	if (
		(b && b !== expected) ||
		(m && short.replaceAll(' ', '') !== normalizeSearch(device.model).replaceAll(' ', ''))
	)
		return 'mismatch';
	return b && m ? 'match' : 'offer';
}
