import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { isMac, submitShortcut } from '#lib/design/hotkeys.svelte.js';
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

	it('свободное значение остаётся после Tab, Enter и уход из поля вызывают свои обработчики', async () => {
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
		await userEvent.clear(field);
		await userEvent.type(field, 'Другое');
		await userEvent.tab();
		expect(field).toHaveValue('Другое');
		expect(onblur).toHaveBeenCalledTimes(1);
	});
});

const models = [{ value: 'iPhone 13 Pro' }, { value: 'iPhone 13' }];

it('точное совпадение выбирается раньше более частого длинного', async () => {
	const onselect = vi.fn();
	render(Combobox, { value: '', items: models, onselect });
	const box = screen.getByRole('combobox');
	await userEvent.type(box, 'iphone 13{Enter}');
	expect(box).toHaveValue('iPhone 13');
	expect(onselect).toHaveBeenCalledExactlyOnceWith('iPhone 13');
});

it('точная подсказка, пришедшая после ввода, выбирается раньше выделенной', async () => {
	const onselect = vi.fn();
	const { rerender } = render(Combobox, {
		value: '',
		items: models.slice(0, 1),
		filter: false,
		onselect
	});
	const box = screen.getByRole('combobox');
	await userEvent.type(box, 'iPhone 13');
	await rerender({ items: models, value: 'iPhone 13' });
	expect(box).toHaveValue('iPhone 13');
	expect(screen.getAllByRole('option', { hidden: true })[0]).toHaveTextContent(/^iPhone 13$/);
	await userEvent.keyboard('{Enter}');
	expect(onselect).toHaveBeenCalledExactlyOnceWith('iPhone 13');
	await userEvent.click(box);
	await userEvent.keyboard('{ArrowDown}{Enter}');
	expect(onselect).toHaveBeenLastCalledWith('iPhone 13 Pro');
});

it.each(['Control', 'Meta'])('%s+Enter не выбирает подсказку', async (mod) => {
	const onselect = vi.fn();
	const onenter = vi.fn();
	render(Combobox, { value: '', items: [{ value: 'A53' }], onselect, onenter });
	const box = screen.getByRole('combobox');
	await userEvent.type(box, 'A5');
	await userEvent.keyboard(`{${mod}>}{Enter}{/${mod}}`);
	expect(box).toHaveValue('A5');
	expect(onselect).not.toHaveBeenCalled();
	expect(onenter).not.toHaveBeenCalled();
});

it('без своего значения Ctrl/⌘+Enter не отправляет прежний выбор', async () => {
	let selected = 'Б-2';
	render(Combobox, {
		value: selected,
		items: [{ value: 'А-1' }, { value: 'Б-2' }],
		allowCustom: false,
		onselect: (value) => (selected = value)
	});
	const box = screen.getByRole('combobox');
	const submit = () =>
		userEvent.keyboard(isMac() ? '{Meta>}{Enter}{/Meta}' : '{Control>}{Enter}{/Control}');
	const sent: string[] = [];
	const stop = submitShortcut(() => sent.push(selected));
	try {
		await userEvent.clear(box);
		await userEvent.type(box, 'А');
		await submit();
		expect(sent).toEqual([]);
		await userEvent.clear(box);
		await submit();
		expect(sent).toEqual([]);
		await userEvent.type(box, 'а-1');
		await submit();
		expect(sent).toEqual(['А-1']);
	} finally {
		stop();
	}
});

it('учитывает неполный ввод, регистр и е вместо ё при выборе по Enter', async () => {
	render(Combobox, { value: '', items: [{ value: 'Ноутбук' }, { value: 'Ёмкость' }] });
	const box = screen.getByRole('combobox');
	await userEvent.type(box, 'ноут');
	expect(screen.getAllByRole('option', { hidden: true })).toHaveLength(1);
	await userEvent.keyboard('{Enter}');
	expect(box).toHaveValue('Ноутбук');
	await userEvent.clear(box);
	await userEvent.type(box, 'емк{Enter}');
	expect(box).toHaveValue('Ёмкость');
});
