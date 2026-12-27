// @vitest-environment node
import { expect, it } from 'vitest';
import { decodeLuminance } from './decoder.js';

/** Синтетическая полоса Code 128 из тех же символов, что в mw-docs/src/barcode.rs. */
function stripes(widths: string) {
	const pixels = [...widths]
		.map((w, i) => Array<number>(Number(w) * 3).fill(i % 2 === 0 ? 0 : 255))
		.flat();
	const line = [...Array<number>(40).fill(255), ...pixels, ...Array<number>(40).fill(255)];
	return decodeLuminance(Uint8ClampedArray.from(Array(64).fill(line).flat()), line.length, 64);
}

it('декодирует Code 128 B и C без BarcodeDetector и не путает пустой кадр с этикеткой', () => {
	// B-2-4: 104, 34, 13, 18, 13, 20, 61, 106.
	expect(
		stripes('211214' + '131123' + '122132' + '223211' + '122132' + '221231' + '221411' + '2331112')
	).toBe('B-2-4');
	// 1234: 105, 12, 34, 82, 106.
	expect(stripes('211232' + '112232' + '131123' + '121241' + '2331112')).toBe('1234');
	expect(decodeLuminance(new Uint8ClampedArray(128 * 64), 128, 64)).toBeNull();
});
