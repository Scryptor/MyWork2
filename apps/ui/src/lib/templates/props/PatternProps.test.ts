import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { editorOf, templateOf } from '../editor-fixtures.test-helper.js';
import PatternProps from './PatternProps.svelte';

it('показывает подпись выравнивания и отменяет выбор за один шаг', async () => {
	const editor = editorOf(
		templateOf('intake_act', [
			{ copies: 'both', body: { type: 'pattern', size_mm: 25, align: 'center' } }
		])
	);
	render(PatternProps, { editor, path: [0] });
	expect(screen.getByText('Выравнивание')).toBeVisible();
	await userEvent.click(screen.getByRole('radio', { name: 'Справа' }));
	expect(editor.template.blocks[0]!.body).toMatchObject({ type: 'pattern', align: 'right' });
	editor.undo();
	expect(editor.template.blocks[0]!.body).toMatchObject({ type: 'pattern', align: 'center' });
});
