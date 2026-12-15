import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { ChecklistItem } from '$api/ChecklistItem';
import { display } from '#lib/design/prefs.svelte.js';
import CheckItemDialog from './CheckItemDialog.svelte';

const port: ChecklistItem = {
	key: 'dock',
	group: 'Разъёмы',
	label: 'Док · справа 2',
	icon: 'hdmi',
	position: { side: 'right', offset: 5730 }
};

async function openItem(item?: ChecklistItem) {
	const user = userEvent.setup();
	const onsave = vi.fn<(item: ChecklistItem) => void>();
	render(
		CheckItemDialog,
		{
			item: item ?? { key: 'new', group: 'Дополнительно', label: '', icon: 'custom' },
			items: item ? [item] : [],
			onclose: vi.fn(),
			onsave
		},
		{ wrapper: Tooltip.Provider }
	);
	const dialog = within(await screen.findByRole('dialog'));
	const change = dialog.getByRole('button', { name: 'Изменить' });
	async function choose() {
		await user.click(change);
		const palette = within(await screen.findByRole('dialog', { name: 'Выберите значок' }));
		const search = palette.getByRole('searchbox', { name: 'Найти значок' });
		return { palette, search };
	}
	return { user, onsave, dialog, change, choose };
}

it('после поиска USB выбирает разъём клавиатурой, оставляя название и раздел пункта', async () => {
	const { user, dialog, onsave, choose, change } = await openItem();
	await user.type(dialog.getByLabelText('Название пункта'), 'Гнездо для дока');
	await fireEvent.input(dialog.getByRole('combobox', { name: 'Раздел' }), {
		target: { value: 'Станция' }
	});
	const { palette, search } = await choose();
	await user.type(search, 'USB');
	expect(palette.getByRole('heading', { name: 'Разъёмы' })).toBeVisible();
	expect(palette.queryByLabelText('Значок Включение')).toBeNull();
	await user.keyboard('{ArrowDown}');
	expect(palette.getByLabelText('Значок USB-A')).toHaveFocus();
	await user.keyboard('{ArrowUp}');
	expect(search).toHaveFocus();
	expect(search).toHaveValue('USB');
	await user.keyboard('{ArrowDown}{ArrowRight}');
	expect(palette.getByLabelText('Значок USB-C')).toHaveFocus();
	await user.keyboard('{Enter}');
	await waitFor(() => expect(change).toHaveFocus());
	expect(dialog.getByText('USB-C')).toBeVisible();
	expect(dialog.getByText(/Разъём можно разместить на схеме/)).toBeVisible();
	await user.click(dialog.getByRole('button', { name: 'Добавить' }));
	expect(onsave).toHaveBeenCalledWith({
		key: 'new',
		label: 'Гнездо для дока',
		group: 'Станция',
		icon: 'usb-c'
	});
});

it('стрелки вверх и вниз идут по рядам после изменения ширины и через заголовки групп', async () => {
	const { user, choose } = await openItem();
	const { palette, search } = await choose();
	await user.type(search, 'USB');
	const icon = (name: string) => palette.getByLabelText('Значок ' + name);
	// jsdom не рассчитывает раскладку CSS Grid. В последнем ряду раздела может быть меньше кнопок.
	function row(top: number, ...names: string[]) {
		names.forEach((name, column) => {
			Object.defineProperties(icon(name), {
				offsetTop: { configurable: true, value: top },
				offsetLeft: { configurable: true, value: column * 160 }
			});
		});
	}
	row(45, 'USB-A', 'USB-C');
	row(96, 'Micro-USB', 'Mini-USB');
	row(161, 'USB-B');
	row(253, 'Передача данных по кабелю');
	await user.keyboard('{ArrowDown}{ArrowDown}');
	expect(icon('Micro-USB')).toHaveFocus();
	await user.keyboard('{ArrowUp}');
	expect(icon('USB-A')).toHaveFocus();
	await user.keyboard('{ArrowRight}{ArrowUp}');
	expect(search).toHaveFocus();

	row(45, 'USB-A', 'USB-C', 'Micro-USB');
	row(96, 'Mini-USB', 'USB-B');
	row(207, 'Передача данных по кабелю');
	await user.keyboard('{ArrowDown}{ArrowRight}{ArrowRight}{ArrowDown}');
	expect(icon('USB-B')).toHaveFocus();
	await user.keyboard('{ArrowDown}');
	expect(icon('Передача данных по кабелю')).toHaveFocus();
	await user.keyboard('{ArrowUp}');
	expect(icon('Mini-USB')).toHaveFocus();
});

it('при пустой выдаче не сохраняет пункт по Ctrl+Enter, Esc закрывает только выбор значка', async () => {
	const { user, dialog, onsave, choose, change } = await openItem(port);
	await user.type(dialog.getByLabelText('Название пункта'), ' 4K');
	const { palette, search } = await choose();
	await user.type(search, 'несуществующий значок');
	expect(palette.getByRole('status')).toHaveTextContent('Значки не найдены');
	expect(palette.queryByRole('button', { name: /^Значок / })).toBeNull();
	await user.keyboard('{ArrowDown}');
	expect(search).toHaveFocus();
	await user.keyboard('{Control>}{Enter}{/Control}');
	expect(onsave).not.toHaveBeenCalled();
	expect(search).toBeVisible();
	await user.keyboard('{Escape}');
	await waitFor(() => expect(change).toHaveFocus());
	expect(dialog.getByText('HDMI')).toBeVisible();
	expect(dialog.getByLabelText('Название пункта')).toHaveValue('Док 4K');
	await user.keyboard('{Control>}{Enter}{/Control}');
	expect(onsave).toHaveBeenCalledWith({ ...port, label: 'Док 4K · справа 2' });
});

it('предупреждает об удалении позиции и сохраняет её при возврате к значку разъёма', async () => {
	const { user, dialog, onsave, choose } = await openItem(port);
	const { palette } = await choose();
	await user.click(palette.getByLabelText('Значок Галочка в круге'));
	expect(dialog.getByText(/исчезнет со схемы/)).toBeVisible();
	const { search } = await choose();
	await user.type(search, 'тайп си{Enter}');
	expect(screen.queryByRole('dialog', { name: 'Выберите значок' })).toBeNull();
	expect(dialog.getByText('USB-C')).toBeVisible();
	expect(dialog.queryByText(/исчезнет со схемы/)).toBeNull();
	expect(dialog.getByRole('button', { name: 'Готово' })).toBeEnabled();
	await user.click(dialog.getByRole('button', { name: 'Готово' }));
	expect(onsave).toHaveBeenCalledWith({ ...port, icon: 'usb-c' });
});

it('на телефоне кнопка «Назад» оставляет введённый текст, при повторном открытии видны все группы', async () => {
	const phone = vi.spyOn(display, 'phone', 'get').mockReturnValue(true);
	try {
		const { user, dialog, choose } = await openItem();
		await user.type(dialog.getByLabelText('Название пункта'), 'Индикация');
		const { palette, search } = await choose();
		await user.type(search, 'usb');
		await user.click(palette.getByRole('button', { name: 'Назад' }));
		expect(dialog.getByLabelText('Название пункта')).toHaveValue('Индикация');
		expect(dialog.getByText('Галочка в круге')).toBeVisible();
		const reopened = await choose();
		expect(reopened.search).toHaveValue('');
		expect(reopened.palette.getByRole('heading', { name: 'Осмотр' })).toBeVisible();
	} finally {
		phone.mockRestore();
	}
});
