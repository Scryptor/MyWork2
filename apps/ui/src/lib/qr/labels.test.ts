import { readFileSync } from 'node:fs';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeAll, expect, it, vi } from 'vitest';
import type { LabelCatalog } from '$api/LabelCatalog';
import type { LabelSpec } from '$api/LabelSpec';
import { Images } from '#lib/labels/images.js';
import { draft } from '#lib/labels/forms.js';
import { blank } from '#lib/labels/editor.js';
import { LabelDocument } from '#lib/labels/document.svelte.js';
import QuickPrint from '#lib/labels/QuickPrint.svelte';
import Properties from '#lib/labels/Properties.svelte';

const catalog: LabelCatalog = {
	forms: JSON.parse(readFileSync('../../crates/mw-thermal/assets/forms.json', 'utf8')),
	fonts: {},
	profiles: [],
	example: {}
};

beforeAll(() => {
	URL.createObjectURL = () => 'blob:qr';
	URL.revokeObjectURL = () => {};
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

it.each([
	['text_qr', 'code', 'Код'],
	['code2d', 'kind', 'Тип кода'],
	['serial', 'code', 'Код']
] as const)('в форме %s значок доступен только для QR-кода', async (id, key, label) => {
	const spec = draft(catalog.forms, id, { [key]: 'qr' });
	const onchange = vi.fn<(s: LabelSpec) => void>();
	const { rerender } = render(
		QuickPrint,
		{
			catalog,
			spec,
			images: new Images(),
			manage: true,
			onform: vi.fn(),
			onchange
		},
		{ wrapper: Tooltip.Provider }
	);
	await userEvent.click(screen.getByRole('radio', { name: 'Telegram' }));
	const chosen = onchange.mock.lastCall![0];
	expect(chosen.values.qr_icon).toBe('telegram');
	await rerender({ spec: chosen });
	screen.getByRole('combobox', { name: label }).focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	await userEvent.click(options.find((o) => o.textContent?.trim() === 'DataMatrix')!);
	const changed = onchange.mock.lastCall![0];
	expect(changed.values).toMatchObject({ [key]: 'datamatrix', qr_icon: '' });
	await rerender({ spec: changed });
	expect(screen.queryByRole('radiogroup', { name: 'Значок QR-кода' })).toBeNull();
});

it('в свойствах слоя код без указания типа остаётся QR-кодом', async () => {
	const doc = new LabelDocument(blank(58, 40));
	doc.add('code', { code: undefined });
	const { rerender } = render(Properties, { doc, layer: doc.current!, fonts: {} });
	await userEvent.click(screen.getByRole('radio', { name: '2ГИС' }));
	expect(doc.current?.qr_icon).toBe('2gis');
	doc.update({ code: 'code128' });
	await rerender({ layer: doc.current! });
	expect(screen.queryByRole('radiogroup', { name: 'Значок QR-кода' })).toBeNull();
});
