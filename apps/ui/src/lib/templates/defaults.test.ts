// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { ru } from '#lib/i18n/ru.js';
import { BLOCK_TYPES, CODE_MAX, newBlock, QR_LINK_MAX } from './defaults.js';

describe('newBlock', () => {
	it('the menu has the types in this order and no calibration marks', () => {
		expect([...BLOCK_TYPES]).toEqual([
			'text',
			'fields',
			'barcode',
			'logo',
			'qr',
			'pattern',
			'signatures',
			'separator',
			'spacer',
			'columns',
			'copy_label',
			'typst_code'
		]);
	});

	it('создаёт каждый тип блока для обеих копий с подписями из словаря', () => {
		const d = ru.templates.defaults;
		for (const label of [d.text, d.fieldLabel, d.signatureLeft, d.signatureRight]) {
			expect(label.trim()).not.toBe('');
		}
		const bodies = {
			text: {
				type: 'text',
				text: d.text,
				size_pt: null,
				bold: false,
				align: 'left',
				one_line: false,
				frame: false,
				numbered: false
			},
			fields: {
				type: 'fields',
				rows: [{ label: d.fieldLabel, value: '', hide_if_empty: false, bold: false }],
				grid: false
			},
			barcode: {
				type: 'barcode',
				height_mm: 12,
				digits: true,
				align: 'center',
				fill: false,
				stretch: false
			},
			logo: { type: 'logo', width_mm: 40, height_mm: 15, align: 'left' },
			qr: {
				type: 'qr',
				link: '{ссылка.telegram}',
				size_mm: 20,
				caption: 'Мы в Telegram',
				align: 'center'
			},
			pattern: { type: 'pattern', size_mm: 25, align: 'center' },
			signatures: { type: 'signatures', left: d.signatureLeft, right: d.signatureRight },
			separator: { type: 'separator' },
			spacer: { type: 'spacer', mm: 4 },
			columns: { type: 'columns', columns: [[], []], gap_mm: 6 },
			copy_label: { type: 'copy_label', align: 'right' },
			typst_code: {
				type: 'typst_code',
				code: '// Свой Typst-код: v("ключ") — значение поля, copy — экземпляр\n#v("order.number")\n'
			}
		} as const;
		for (const type of BLOCK_TYPES) {
			expect(newBlock(type)).toEqual({ copies: 'both', body: bodies[type] });
		}
	});

	it('defaults the pattern to the service copy on two-copy layouts', () => {
		expect(newBlock('pattern', 'sheet_per_copy').copies).toBe('service');
		expect(newBlock('pattern', 'one_per_page').copies).toBe('both');
		expect(newBlock('text', 'sheet_per_copy').copies).toBe('both');
	});

	it('ограничивает длину кода и ссылки QR как в модели документа', () => {
		expect(CODE_MAX).toBe(20_000);
		expect(QR_LINK_MAX).toBe(500);
	});

	it('добавление в колонку одного блока не меняет другой блок и следующее создание', () => {
		const first = newBlock('columns').body;
		const second = newBlock('columns').body;
		if (first.type !== 'columns' || second.type !== 'columns') throw Error('Ожидались колонки');
		first.columns[0]!.push(newBlock('text'));
		expect(first.columns[1]).toEqual([]);
		expect(second.columns).toEqual([[], []]);
		expect(newBlock('columns').body).toEqual(second);
	});

	it('does not make calibration marks: they belong to the calibration label only', () => {
		// @ts-expect-error -- the type refuses it; the check at run time is for what the types miss
		expect(() => newBlock('calibration_marks')).toThrow();
	});
});
