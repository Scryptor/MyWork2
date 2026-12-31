import type { LabelForm } from '$api/LabelForm';
import type { LabelSpec } from '$api/LabelSpec';
import type { LabelProfile } from '$api/LabelProfile';
import type { Layout, Paper } from './editor.js';

export const fieldTypes = [
	'text',
	'textarea',
	'select',
	'checkbox',
	'range',
	'number',
	'date',
	'multi',
	'image',
	'icon',
	'qr_icon',
	'layout'
] as const;
export interface Field {
	name: string;
	label: string;
	type: (typeof fieldTypes)[number];
	default: unknown;
	placeholder?: string;
	help?: string;
	min?: number;
	max?: number;
	step?: number;
	integer?: boolean;
	options?: [string, string, { icon?: string; group?: string }?][];
}
export function fields(form: LabelForm): Field[] {
	return form.fields as unknown as Field[];
}
export function draft(
	forms: LabelForm[],
	id: string,
	overrides: Record<string, unknown> = {}
): LabelSpec {
	const form = forms.find((f) => f.id === id);
	if (!form) throw new Error('Форма не поддерживается этой версией MyWork');
	const values = Object.fromEntries(fields(form).map((i) => [i.name, i.default]));
	return { template: id, version: form.version, values: { ...values, ...overrides } };
}
export function issueFor({ template, values }: LabelSpec) {
	if (
		['text', 'text_qr', 'icon_text', 'cable_flag'].includes(template) &&
		!String(values.text ?? '').trim()
	)
		return 'Введите текст';
	if (template === 'image' && !values.image) return 'Добавьте изображение';
	if (template === 'editor' && !(values.layout as Layout)?.layers.some((l) => !l.hidden))
		return 'Добавьте видимый слой';
	if (Object.values(values).includes(null)) return 'Проверьте заполнение полей';
	return '';
}
export function editorSpec(layout: Layout): LabelSpec {
	return {
		version: 1,
		template: 'editor',
		values: { layout, orientation: layout.width < layout.height ? 'portrait' : 'landscape' }
	};
}
export function paperSize(profile: LabelProfile, portrait = false): Paper {
	const a = profile.width_mm,
		b = profile.height_mm;
	return a < b === portrait ? { width: a, height: b } : { width: b, height: a };
}
export const directions = [
	{ value: 'landscape', label: 'Альбомная' },
	{ value: 'portrait', label: 'Книжная' }
];
export function examples(
	forms: LabelForm[]
): { title: string; spec: LabelSpec | null; detail: string }[] {
	return [
		{ title: 'Микросхема', detail: 'NE555 · DIP-8 · A-12', spec: null },
		{
			title: 'Резистор',
			detail: '4,7 кОм · 0805',
			spec: draft(forms, 'electronics', { values: '4k7', package: '0805' })
		},
		{
			title: 'Конденсатор',
			detail: '100 нФ · X7R',
			spec: draft(forms, 'electronics', { kind: 'capacitor', values: '100n; 0805; X7R' })
		},
		{ title: 'Разъём', detail: 'USB-C · 16 контактов', spec: draft(forms, 'icon_text') },
		{
			title: 'Плата',
			detail: 'Модуль питания · Rev. B',
			spec: draft(forms, 'icon_text', { text: 'Модуль питания\nRev. B', icon: 'fx:pcb' })
		},
		{
			title: 'Кабель',
			detail: 'USB-C · стенд 2',
			spec: draft(forms, 'cable_flag', { text: 'USB-C · стенд 2' })
		}
	];
}
export const optionsOf = (fonts: Record<string, string>) =>
	Object.entries(fonts).map(([value, label]) => ({ value, label }));
export const codes = [
	['qr', 'QR-код'],
	['datamatrix', 'DataMatrix'],
	['gs1', 'GS1 DataMatrix'],
	['code128', 'Code 128'],
	['ean13', 'EAN-13'],
	['ean8', 'EAN-8'],
	['code39', 'Code 39'],
	['upca', 'UPC-A'],
	['itf', 'ITF']
].map(([value, label]) => ({ value: value!, label: label! }));
export const angles = [0, 90, 180, 270].map((value) => ({ value, label: value + '°' }));
