import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import { newBlock } from '../defaults.js';
import { editorOf, templateOf } from '../editor-fixtures.test-helper.js';
import SpacingProps from './SpacingProps.svelte';

it('показывает межстрочный интервал в пунктах с учётом кегля блока и сохраняет остальные параметры', async () => {
	const body = newBlock('text').body;
	if (body.type !== 'text') throw new Error('Ожидался текст');
	const original = { band: false, keep_next: true, left_mm: 0.11, leading_em: 0.18 };
	const editor = editorOf(
		templateOf('intake_act', [{ body: { ...body, size_pt: 7 }, copies: 'both', print: original }])
	);
	render(SpacingProps, { editor, path: [0] });
	const leading = screen.getByRole('textbox', { name: 'Межстрочный интервал, пт' });
	expect(leading).toHaveValue('1,26');
	await fireEvent.input(leading, { target: { value: '1,4' } });
	expect(editor.template.blocks[0]!.print).toEqual({ ...original, leading_em: 0.2 });
	await fireEvent.input(leading, { target: { value: '' } });
	expect(editor.template.blocks[0]!.print).toEqual({ band: false, keep_next: true, left_mm: 0.11 });
	editor.dispose();
});
