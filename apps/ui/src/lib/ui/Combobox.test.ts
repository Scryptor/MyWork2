import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import Combobox from './Combobox.svelte';

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

describe('Combobox: Enter and leaving the field', () => {
	it('opens on a click before typing, narrows the options and accepts a click', async () => {
		const user = userEvent.setup();
		render(Combobox, {
			value: '',
			items: [{ value: 'Ноутбук' }, { value: 'Планшет' }],
			label: 'Тип устройства'
		});
		const field = screen.getByRole('combobox', { name: 'Тип устройства' });
		await user.click(field);
		// jsdom does not position the popup.
		const options = () => screen.getAllByRole('option', { hidden: true });
		expect(options()).toHaveLength(2);
		await user.keyboard('ноут');
		expect(options()).toHaveLength(1);
		await user.click(options()[0]!);
		expect(field).toHaveValue('Ноутбук');
		expect(field).toHaveAttribute('aria-expanded', 'false');
	});

	it('a free text: Enter and leaving the field tell the owner, a key does not', async () => {
		const onenter = vi.fn();
		const onblur = vi.fn();
		render(Combobox, {
			value: '',
			items: [{ value: 'Europe/Moscow' }],
			label: 'Зона',
			onenter,
			onblur
		});
		const field = screen.getByRole('combobox', { name: 'Зона' });
		await userEvent.type(field, 'Mars/Olympus');
		expect(onenter).not.toHaveBeenCalled();
		await userEvent.keyboard('{Enter}');
		expect(onenter).toHaveBeenCalledTimes(1);
		await userEvent.tab();
		expect(onblur).toHaveBeenCalledTimes(1);
	});
});
