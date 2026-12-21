import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import PhoneInput from './PhoneInput.svelte';
import Harness from './FieldHarness.test-helper.svelte';

describe('PhoneInput', () => {
	it('не предлагает номер сотрудника для карточки клиента', () => {
		render(Harness, { kind: 'phone' });
		const input = screen.getByLabelText('Телефон');
		expect(input).toHaveAttribute('autocomplete', 'off');
		expect(input).toHaveAttribute('inputmode', 'tel');
	});
	it('emits digits and shows the pretty form without focus', async () => {
		render(Harness, { kind: 'phone' });
		const input = screen.getByLabelText('Телефон');
		await userEvent.click(input);
		await userEvent.type(input, '+7 (921) 123-45-67');
		expect(screen.getByTestId('out')).toHaveTextContent('79211234567');
		await userEvent.tab();
		expect(input).toHaveValue('+7 921 123-45-67');
	});
	it('keeps typed text while focused when value changes from outside; leaving shows the value', async () => {
		const onwrite = vi.fn();
		const { rerender } = render(Harness, { kind: 'phone', phone: '70000000001', onwrite });
		const input = screen.getByLabelText('Телефон');
		await userEvent.click(input);
		await userEvent.clear(input);
		await userEvent.type(input, '7921');
		expect(screen.getByTestId('out')).toHaveTextContent('7921');
		onwrite.mockClear();
		await rerender({ phone: '70001234567' }); // a late server answer
		expect(input).toHaveFocus();
		expect(input).toHaveValue('7921');
		await userEvent.tab();
		expect(input).toHaveValue('+7 000 123-45-67');
		expect(screen.getByTestId('out')).toHaveTextContent('70001234567');
		expect(onwrite).not.toHaveBeenCalled();
	});
});

describe('телефон с выбором страны', () => {
	function setup() {
		const oncommit = vi.fn();
		render(PhoneInput, { value: '', label: 'Телефон', defaultCountry: 'RU', oncommit });
		const input = screen.getByRole('textbox', { name: 'Телефон' }) as HTMLInputElement;
		return { user: userEvent.setup(), input, oncommit };
	}

	it('кнопка +7 не подставляет цифры до ввода и не вызывает сохранение', async () => {
		const { user, input, oncommit } = setup();
		expect(screen.getByRole('button', { name: /Россия.*\+7/ })).toBeVisible();
		await user.click(input);
		expect(input).toHaveValue('');
		await user.tab();
		expect(oncommit).not.toHaveBeenCalled();
	});

	it('код распознаётся и при наборе по символам, очищается до значения по умолчанию', async () => {
		const { user, input, oncommit } = setup();
		await user.type(input, '+1');
		expect(screen.getByRole('button', { name: /\+1/ })).toBeVisible();
		expect(input).toHaveValue('');
		await user.keyboard('2025550143');
		expect(input).toHaveValue('2025550143');
		await user.clear(input);
		expect(screen.getByRole('button', { name: /Россия.*\+7/ })).toBeVisible();
		await user.keyboard('89000000000');
		expect(input).toHaveValue('9000000000');
		expect(oncommit).not.toHaveBeenCalled();
		await user.tab();
		expect(oncommit).toHaveBeenCalledWith({ phone: '79000000000', country: 'RU', note: '' });
	});

	it.each(['889000000000', '879123456789', '789000000000', '779000000000'])(
		'при наборе %s сохраняет лишнюю цифру для исправления, как при вставке',
		async (text) => {
			const { user, input, oncommit } = setup();
			await user.type(input, text);
			await user.tab();
			expect(input).toHaveValue(text);
			expect(input).toHaveAttribute('aria-invalid', 'true');
			expect(oncommit).not.toHaveBeenCalled();
			await user.click(input);
			await user.keyboard('{Backspace}');
			await user.tab();
			expect(oncommit).toHaveBeenCalledWith({
				phone: '7' + text.slice(1, -1),
				country: expect.any(String),
				note: ''
			});
		}
	);

	it('лишняя цифра в середине 8 800 не заменяет скрытую восьмёрку и не уводит курсор в конец', async () => {
		const { user, input, oncommit } = setup();
		await user.type(input, '88005550143');
		expect(input).toHaveValue('8005550143');
		input.setSelectionRange(3, 3);
		await user.keyboard('9');
		expect(input).toHaveValue('880095550143');
		expect(input.selectionStart).toBe(5);
		await user.tab();
		expect(input).toHaveAttribute('aria-invalid', 'true');
		expect(oncommit).not.toHaveBeenCalled();
	});

	it('при выборе страны оставляет ошибочный ввод с добавочным до исправления', async () => {
		const { user, input, oncommit } = setup();
		await user.type(input, '9000000 доб. 123');
		await user.click(screen.getByRole('button', { name: /Россия.*\+7/ }));
		await waitFor(() => expect(screen.getByLabelText('Страна или код')).toHaveFocus());
		await user.keyboard('Без префикса{Enter}');
		await waitFor(() => expect(input).toHaveFocus());
		await user.tab();
		expect(screen.getByText(/Введите один номер/)).toBeVisible();
		expect(input).toHaveValue('9000000 доб. 123');
		expect(oncommit).not.toHaveBeenCalled();
	});

	it('заново определяет страну при полной замене сохранённого номера с общим кодом', async () => {
		const oncommit = vi.fn();
		const row = { phone: '12025550143', country: 'US', note: '' };
		render(PhoneInput, { row, label: 'Телефон', defaultCountry: 'RU', oncommit });
		const input = screen.getByRole('textbox', { name: 'Телефон' });
		const user = userEvent.setup();
		await user.click(input);
		await user.paste('+1 416 555-0143');
		expect(screen.getByRole('button', { name: /Канада.*\+1/ })).toBeVisible();
		await user.tab();
		expect(oncommit).toHaveBeenCalledWith({ phone: '14165550143', country: 'CA', note: '' });
	});

	it('вставка заменяет номер, целиком копируется с кодом, фрагмент отдельно', async () => {
		const { user, input } = setup();
		await user.type(input, '812');
		await user.paste('+1 (202) 555-0143');
		expect(input).toHaveValue('202 555-0143');
		input.select();
		expect((await user.copy())?.getData('text/plain')).toBe('+12025550143');
		input.setSelectionRange(0, 3);
		expect((await user.copy())?.getData('text/plain')).toBe('202');
		await user.paste('+375 29 000 00 00');
		expect(screen.getByRole('button', { name: /Беларусь.*\+375/ })).toBeVisible();
		expect(input).toHaveValue('29 000 00 00');
	});

	it('при замене всего ввода возвращает автоматический код к обычному, при правке части сохраняет', async () => {
		const { user, input, oncommit } = setup();
		await user.click(input);
		await user.paste('+1 202 555-0143');
		input.setSelectionRange(0, 3);
		await user.keyboard('3');
		expect(screen.getByRole('button', { name: /\+1/ })).toBeVisible();
		input.select();
		await user.keyboard('8');
		expect(screen.getByRole('button', { name: /Россия.*\+7/ })).toBeVisible();
		await user.keyboard('9000000000');
		await user.paste('+375 29 000 00 00');
		input.select();
		await user.paste('8 (900) 000-00-00');
		expect(input).toHaveValue('900 000-00-00');
		await user.tab();
		expect(oncommit).toHaveBeenCalledWith({ phone: '79000000000', country: 'RU', note: '' });
	});

	it('откладывает запись при переходе к кнопке страны до выхода из всей строки', async () => {
		const { user, input, oncommit } = setup();
		await user.type(input, '9000000000');
		await user.tab({ shift: true });
		expect(oncommit).not.toHaveBeenCalled();
		await user.tab({ shift: true });
		expect(oncommit).toHaveBeenCalledOnce();
	});

	it('при вставке полного номера через 8 заменяет прежний телефон целиком', async () => {
		const { user, input, oncommit } = setup();
		await user.click(input);
		await user.paste('+1 202 555-0143');
		input.setSelectionRange(3, 3);
		await user.paste('8 900 000 00 00');
		expect(input).toHaveValue('900 000-00-00');
		await user.tab();
		expect(oncommit).toHaveBeenCalledWith({ phone: '79000000000', country: 'RU', note: '' });
	});

	it('для общего диапазона показывает код без догадки о стране', async () => {
		const { user, input, oncommit } = setup();
		await user.click(input);
		await user.paste('+1 800 555-0143');
		expect(screen.getByRole('button', { name: /Международный код.*\+1/ })).toBeVisible();
		await user.tab();
		expect(oncommit).toHaveBeenCalledWith({ phone: '18005550143', country: 'intl', note: '' });
	});

	it('не склеивает два телефона и не обрезает добавочный', async () => {
		const { user, input, oncommit } = setup();
		await user.type(input, '123');
		for (const text of ['+7 900 000 00 00\n+1 202 555 0143', '123456 доб. 7', '123456 987654']) {
			await user.paste(text);
			expect(screen.getByText(/Введите один номер/)).toBeVisible();
			expect(input).toHaveValue('123');
		}
		await user.tab();
		expect(oncommit).not.toHaveBeenCalled();
	});

	it('переводит фокус в поиск, Escape закрывает только список, Enter возвращает фокус', async () => {
		Element.prototype.scrollIntoView ??= () => {};
		const { user, input, oncommit } = setup();
		await user.type(input, '290000000');
		const button = screen.getByRole('button', { name: /Россия.*\+7/ });
		await user.click(button);
		const search = await screen.findByLabelText('Страна или код');
		await waitFor(() => expect(search).toHaveFocus());
		await user.keyboard('{Escape}');
		await waitFor(() => expect(screen.queryByLabelText('Страна или код')).toBeNull());
		await user.click(button);
		await waitFor(() => expect(screen.getByLabelText('Страна или код')).toHaveFocus());
		await user.keyboard('375{ArrowDown}{Enter}');
		await waitFor(() => expect(input).toHaveFocus());
		expect(screen.getByRole('button', { name: /Беларусь.*\+375/ })).toBeVisible();
		expect(oncommit).not.toHaveBeenCalled();
		await fireEvent.blur(input);
		expect(oncommit).toHaveBeenCalledWith({ phone: '375290000000', country: 'BY', note: '' });
	});
});
