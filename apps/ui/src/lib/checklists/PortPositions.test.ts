import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { ChecklistItem } from '$api/ChecklistItem';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import PortPositions from './PortPositions.svelte';
import TemplateEditor from './TemplateEditor.svelte';

const item: ChecklistItem = { key: 'usb-a', icon: 'usb-a', group: 'Порты', label: 'USB-A' };
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(button(name));

it('показывает названия до применения и не меняет исходный список при отмене', async () => {
	const onclose = vi.fn();
	const onapply = vi.fn();
	render(PortPositions, { item, items: [item], onapply, onclose }, { wrapper: Tooltip.Provider });
	await screen.findByRole('dialog', { name: 'Расположение разъёмов' });
	expect(button('Применить')).toBeDisabled();
	await click('Добавить слева');
	await click('Добавить слева');
	await click('Добавить справа');
	expect(screen.getByText('USB-A · слева 2')).toBeVisible();
	expect(screen.getByText('USB-A · справа')).toBeVisible();
	await click('Отмена');
	expect(onclose).toHaveBeenCalledOnce();
	expect(onapply).not.toHaveBeenCalled();
});
it('ограничивает счётчик количеством доступных мест', async () => {
	const items = [
		item,
		...Array.from({ length: 47 }, (_, i) => ({ ...item, key: 'x' + i, label: 'Другой ' + i }))
	];
	render(
		PortPositions,
		{ item, items, onapply: vi.fn(), onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	await click('Добавить сзади');
	expect(button('Добавить спереди')).toBeDisabled();
	expect(button('Применить')).toBeEnabled();
	await click('Убрать сзади');
	expect(button('Добавить спереди')).toBeEnabled();
});
it('редактор заменяет пункт расположениями и при повторной правке меняет сразу весь набор', async () => {
	const onsave = vi.fn<(value: ChecklistTemplate) => void>();
	render(
		TemplateEditor,
		{
			template: { id: 'laptop', name: 'Ноутбук', items: [item] },
			onsave,
			oncancel: vi.fn(),
			busy: false
		},
		{ wrapper: Tooltip.Provider }
	);
	await fireEvent.click(screen.getByLabelText('Расположение USB-A'));
	let dialog = within(await screen.findByRole('dialog'));
	await fireEvent.click(dialog.getByLabelText('Добавить справа'));
	await fireEvent.click(dialog.getByLabelText('Добавить слева'));
	await click('Применить');
	expect(screen.getByLabelText('В шаблоне · USB-A')).toBeDisabled();
	await fireEvent.click(screen.getByLabelText('Расположение USB-A · справа'));
	dialog = within(await screen.findByRole('dialog'));
	await fireEvent.click(dialog.getByLabelText('Добавить спереди'));
	await fireEvent.click(dialog.getByLabelText('Убрать слева'));
	await click('Применить');
	await click('Сохранить шаблон');
	expect(onsave.mock.calls[0]![0].items.map((i) => i.label)).toEqual([
		'USB-A · справа',
		'USB-A · спереди'
	]);
});

it('соблюдает предел даже при длинном названии с ошибкой', async () => {
	const long = { ...item, label: 'П'.repeat(40) };
	const items = [
		long,
		...Array.from({ length: 46 }, (_, i) => ({ ...item, key: 'x' + i, label: 'Проверка ' + i }))
	];
	render(
		PortPositions,
		{ item: long, items, onapply: vi.fn(), onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	await click('Добавить слева');
	await click('Добавить справа');
	expect(button('Применить')).toBeDisabled();
	expect(button('Добавить спереди')).toBeDisabled();
	expect(screen.getByRole('alert')).toHaveTextContent('40');
});
