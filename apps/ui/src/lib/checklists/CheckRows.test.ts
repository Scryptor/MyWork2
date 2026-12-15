import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeAll, expect, it, vi } from 'vitest';
import type { Checklist } from '$api/Checklist';
import type { ChecklistItem } from '$api/ChecklistItem';
import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
import CheckRows from './CheckRows.svelte';
import { catalog } from './catalog.js';
import { blank, mark } from './inspection.js';
import { isPort } from './positions.js';

beforeAll(() => {
	Element.prototype.scrollIntoView ??= () => {};
});

const item = (key: string) => catalog.find((i) => i.key === key)!;
function rows(items: ChecklistItem[], readonly = false) {
	const sheet = mark(
		blank({ id: 'mine', name: 'Мой набор', items }),
		items[0]!.key,
		'defect',
		'Скол'
	);
	const onchange = vi.fn<(sheet: Checklist) => void>();
	const onposition = vi.fn<(item: ChecklistItem) => void>();
	const view = render(
		CheckRows,
		{ sheet, readonly, onchange, onposition },
		{ wrapper: Tooltip.Provider }
	);
	return { sheet, onchange, onposition, view };
}
const button = (name: string) => screen.getByRole('button', { name });
async function open(name = 'Добавить разъём') {
	await fireEvent.click(button(name));
	return within(await screen.findByRole('dialog'));
}

it('добавляет разъём в конец его раздела, сохраняя исходный набор и ответы', async () => {
	const { sheet, onchange, view, onposition } = rows([item('hdmi'), item('power')]);
	const dialog = await open();
	expect(dialog.queryByLabelText('Добавить Кнопки')).toBeNull();
	await fireEvent.input(dialog.getByLabelText('Найти проверку'), {
		target: { value: 'тандерболт' }
	});
	await fireEvent.click(dialog.getByLabelText('Добавить Thunderbolt'));
	const next = onchange.mock.calls[0]![0];
	expect(sheet.template.items).toHaveLength(2);
	expect(next).toEqual({
		...sheet,
		template: {
			...sheet.template,
			items: [item('hdmi'), item('thunderbolt'), item('power')]
		}
	});
	await view.rerender({ sheet: next });
	await fireEvent.click(button('Расположение — Thunderbolt'));
	expect(onposition).toHaveBeenCalledWith(item('thunderbolt'));
});

it('для повторного USB-A предлагает изменить количество имеющихся разъёмов без дубликата', async () => {
	const usb = { ...item('usb-a'), key: 'usb-a-left-1', label: 'USB-A · слева' };
	const { onchange, onposition } = rows([usb]);
	const dialog = await open();
	expect(dialog.queryByLabelText('Добавить USB-A')).toBeNull();
	await fireEvent.click(dialog.getByLabelText('Расположение — USB-A'));
	expect(onposition).toHaveBeenCalledWith(usb);
	expect(onchange).not.toHaveBeenCalled();
});

it('добавляет отсутствующий разъём после переименования прежнего, сохраняя его отметку', async () => {
	const renamed = { ...item('hdmi'), label: 'HDMI док-станции' };
	const { sheet, onchange } = rows([renamed]);
	const dialog = await open();
	await fireEvent.click(dialog.getByLabelText('Добавить HDMI'));
	const next = onchange.mock.calls[0]![0];
	expect(next.template.items).toEqual([
		renamed,
		expect.objectContaining({ label: 'HDMI', icon: 'hdmi' })
	]);
	expect(next.template.items[1]!.key).not.toBe(renamed.key);
	expect(next.results).toEqual(sheet.results);
});

it('добавляет в раздел «Разъемы» без дублирования раздела из-за буквы ё', async () => {
	const port = { ...item('usb-a'), group: 'Разъемы' };
	const { onchange } = rows([port]);
	const dialog = await open();
	await fireEvent.click(dialog.getByLabelText('Добавить HDMI'));
	expect(onchange.mock.calls[0]![0].template.items[1]!.group).toBe('Разъемы');
});

it('свой пункт не дублирует уже указанное гнездо и не добавляет общую проверку для него', async () => {
	const port = { ...item('usb-a'), key: 'usb-a-left-1', label: 'USB-A · слева' };
	rows([port]);
	const dialog = await open();
	await fireEvent.click(dialog.getByRole('button', { name: 'Свой пункт' }));
	const custom = within(await screen.findByRole('dialog', { name: 'Новый пункт' }));
	const add = custom.getByRole('button', { name: 'Добавить' });
	const label = custom.getByLabelText('Название пункта');
	for (const value of ['USB-A', 'usb-a · слева 1']) {
		await fireEvent.input(label, { target: { value } });
		expect(add).toBeDisabled();
	}
	await fireEvent.input(label, { target: { value: 'USB-A · справа' } });
	expect(add).toBeEnabled();
});

it('Ctrl+Enter в названии своего пункта применяет его один раз', async () => {
	const { onchange } = rows([item('power')]);
	const dialog = await open();
	await fireEvent.click(dialog.getByRole('button', { name: 'Свой пункт' }));
	const custom = within(await screen.findByRole('dialog', { name: 'Новый пункт' }));
	const label = custom.getByLabelText('Название пункта');
	label.focus();
	await fireEvent.input(label, { target: { value: 'Док X' } });
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(onchange).toHaveBeenCalledOnce();
});

it('позволяет добавить свой разъём из пустого поиска, не вводя название повторно', async () => {
	const { onchange } = rows([item('power')]);
	const dialog = await open();
	await fireEvent.input(dialog.getByLabelText('Найти проверку'), { target: { value: 'Док X' } });
	await fireEvent.click(dialog.getByRole('button', { name: 'Свой пункт' }));
	const custom = within(await screen.findByRole('dialog', { name: 'Новый пункт' }));
	expect(custom.getByLabelText('Название пункта')).toHaveValue('Док X');
	await fireEvent.click(custom.getByRole('button', { name: 'Отмена' }));
	expect(onchange).not.toHaveBeenCalled();
});

it('создаёт раздел для первого разъёма и позволяет указать расположение своего разъёма', async () => {
	const { onchange } = rows([item('power')]);
	const dialog = await open();
	await fireEvent.click(dialog.getByRole('button', { name: 'Свой пункт' }));
	const custom = within(await screen.findByRole('dialog', { name: 'Новый пункт' }));
	await fireEvent.input(custom.getByLabelText('Название пункта'), { target: { value: ' Док X ' } });
	await fireEvent.click(custom.getByRole('button', { name: 'Добавить' }));
	const added = onchange.mock.calls[0]![0].template.items[1]!;
	expect(added.group).toBe('Разъёмы');
	expect(added.label).toBe('Док X');
	expect(isPort(added)).toBe(true);
});

it('добавляет проверку в текущий раздел, распознаёт повтор по названию и не отправляет мастер', async () => {
	const save = vi.fn();
	const stop = submitShortcut(save);
	try {
		const { onchange } = rows([{ ...item('power'), key: 'mine', label: 'вКЛЮЧЕНИЕ' }]);
		const dialog = await open('Добавить пункт');
		await userEvent.keyboard('{Control>}{Enter}{/Control}');
		expect(save).not.toHaveBeenCalled();
		expect(onchange).not.toHaveBeenCalled();
		expect(dialog.queryByLabelText('Добавить Включение')).toBeNull();
		await fireEvent.click(dialog.getByLabelText('Добавить Аккумулятор'));
		expect(onchange.mock.calls[0]![0].template.items[1]).toEqual(item('battery'));
	} finally {
		stop();
	}
});

it('скрывает добавление в режиме чтения и запрещает его на пределе в 48 пунктов', async () => {
	const { view } = rows([item('usb-a')], true);
	expect(screen.queryByRole('button', { name: /Добавить/ })).toBeNull();
	await view.rerender({
		readonly: false,
		sheet: blank({ id: 'all', name: 'Все', items: catalog.slice(0, 48) })
	});
	expect(button('Добавить разъём')).toBeDisabled();
});
