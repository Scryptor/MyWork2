import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import Harness from './PatternFieldHarness.test-helper.svelte';

// What bits-ui calls on a pointer press and jsdom does not have.
beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

const field = () => screen.getByRole('button', { name: 'Графический ключ' });
const out = () => screen.getByTestId('out').textContent;

async function open() {
	await userEvent.click(field());
	const dialog = await screen.findByRole('dialog', { name: 'Графический ключ' });
	const inside = within(dialog);
	return {
		dialog,
		size: (n: number) => userEvent.click(inside.getByText(`${n}×${n}`)),
		press: async (...points: number[]) => {
			for (const n of points) await userEvent.click(inside.getByLabelText(`Точка ${n}`));
		},
		button: (text: string) => inside.getByText(text).closest('button')!
	};
}
const closed = () =>
	waitFor(() => expect(screen.queryByRole('dialog', { hidden: true })).toBeNull());

describe('PatternField', () => {
	it('держит рисунки отдельно до «Готово», открывается на сохранённой сетке и считает точки', async () => {
		render(Harness, { value: '1596' });
		let p = await open();
		await p.size(4);
		expect(p.button('Готово')).toBeDisabled();
		await p.press(1, 16);
		expect(p.dialog).toHaveTextContent('1 · 6 · 11 · 16');
		await p.size(5);
		await p.press(21, 22, 23);
		expect(p.button('Готово')).toBeDisabled();
		await p.size(3);
		expect(p.dialog).toHaveTextContent('1 · 5 · 9 · 6');
		await p.size(4);
		await userEvent.click(p.button('Готово'));
		await closed();
		expect(out()).toBe('4:1,6,11,16');
		expect(field()).toHaveTextContent('4 точки');
		expect(field()).toHaveTextContent('4×4');
		p = await open();
		expect(p.dialog).toHaveTextContent('1 · 6 · 11 · 16');
		await p.size(5);
		expect(p.dialog).not.toHaveTextContent('21 · 22 · 23');
		await p.press(1, 25);
		await userEvent.click(p.button('Отмена'));
		await closed();
		expect(out()).toBe('4:1,6,11,16');
	});

	it('the field tells whether a pattern is set and how many points it has', () => {
		const { unmount } = render(Harness);
		expect(field()).toHaveTextContent('Не задан');
		unmount();
		render(Harness, { value: '15963' });
		expect(field()).toHaveTextContent('Задан, 5 точек');
		// «Что это?» of the field.
		expect(screen.getByRole('button', { name: 'Что такое «Графический ключ»' })).toBeTruthy();
	});

	it('«Готово» takes a pattern of four points and more; until then it is not available', async () => {
		const onchange = vi.fn();
		render(Harness, { onchange });
		const p = await open();
		await p.press(1, 5, 9);
		expect(p.button('Готово')).toBeDisabled();
		await p.press(6);
		expect(p.button('Готово')).toBeEnabled();
		await userEvent.click(p.button('Готово'));
		await closed();
		expect(onchange).toHaveBeenCalledExactlyOnceWith('1596');
		expect(field()).toHaveTextContent('Задан, 4 точки');
	});

	it('an empty pattern is taken too: the pattern is removed', async () => {
		const onchange = vi.fn();
		render(Harness, { value: '1596', onchange });
		const p = await open();
		expect(p.dialog).toHaveTextContent('1 · 5 · 9 · 6');
		await userEvent.click(p.button('Сбросить'));
		expect(p.button('Готово')).toBeEnabled();
		await userEvent.click(p.button('Готово'));
		await closed();
		expect(onchange).toHaveBeenCalledExactlyOnceWith('');
		expect(field()).toHaveTextContent('Не задан');
	});

	it('«Отмена» после сброса и незаконченного рисунка оставляет прежний ключ', async () => {
		const onchange = vi.fn();
		render(Harness, { value: '1596', onchange });
		const p = await open();
		await userEvent.click(p.button('Сбросить'));
		await p.press(2, 4);
		expect(p.button('Готово')).toBeDisabled();
		await userEvent.click(p.button('Отмена'));
		await closed();
		expect(onchange).not.toHaveBeenCalled();
		expect(out()).toBe('1596');
		expect((await open()).dialog).toHaveTextContent('1 · 5 · 9 · 6');
	});

	it('closing without «Готово» drops what was pressed: the next opening starts from the value', async () => {
		const onchange = vi.fn();
		render(Harness, { value: '1596', onchange });
		let p = await open();
		await p.press(3);
		expect(p.dialog).toHaveTextContent('1 · 5 · 9 · 6 · 3');
		await userEvent.keyboard('{Escape}');
		await closed();
		expect(onchange).not.toHaveBeenCalled();
		expect(out()).toBe('1596');
		p = await open();
		expect(p.dialog).toHaveTextContent('1 · 5 · 9 · 6');
		expect(p.dialog).not.toHaveTextContent('1 · 5 · 9 · 6 · 3');
	});

	it('«Готово» with the pattern as it was closes without a change', async () => {
		const onchange = vi.fn();
		render(Harness, { value: '1596', onchange });
		const p = await open();
		await userEvent.click(p.button('Готово'));
		await closed();
		expect(onchange).not.toHaveBeenCalled();
	});

	it('Ctrl+Enter is «Готово» while the dialog is open', async () => {
		const onchange = vi.fn();
		render(Harness, { onchange });
		const p = await open();
		await p.press(7, 5, 3, 6);
		await userEvent.keyboard('{Control>}{Enter}{/Control}');
		await closed();
		expect(onchange).toHaveBeenCalledExactlyOnceWith('7536');
	});

	it('disabled: the field does not open', () => {
		render(Harness, { value: '1596', disabled: true });
		expect(field()).toBeDisabled();
		expect(field()).toHaveTextContent('Задан, 4 точки');
	});
});
