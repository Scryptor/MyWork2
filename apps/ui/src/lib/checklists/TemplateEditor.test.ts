import { render, screen, within, fireEvent } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import userEvent from '@testing-library/user-event';
import { beforeAll, expect, it, vi } from 'vitest';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import { builtins, catalog } from './catalog.js';
import TemplateEditor from './TemplateEditor.svelte';
import CheckIcon from './CheckIcon.svelte';

vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn(async () => []) }));

beforeAll(() => {
	Element.prototype.scrollIntoView ??= () => {};
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
});

function editor(template: ChecklistTemplate = { id: 'custom', name: '', items: [] }) {
	const onsave = vi.fn<(t: ChecklistTemplate) => void>();
	render(
		TemplateEditor,
		{ template, onsave, oncancel: vi.fn(), busy: false },
		{ wrapper: Tooltip.Provider }
	);
	return onsave;
}
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(screen.getByLabelText(name));

it('добавляет порт из справочника и сохраняет независимую копию для другой стороны', async () => {
	const save = editor();
	const user = userEvent.setup();
	await user.type(screen.getByLabelText('Название шаблона'), ' Ноутбук Pro ');
	expect(button('Сохранить шаблон')).toBeDisabled();
	await user.type(screen.getByLabelText('Найти проверку'), 'тайп си');
	await click('Добавить USB-C');
	await click('Копировать USB-C');
	const dialog = within(await screen.findByRole('dialog'));
	const label = dialog.getByLabelText('Название пункта');
	expect(label).toHaveValue('USB-C 2');
	expect(dialog.getByRole('button', { name: 'Добавить' })).toBeEnabled();
	await user.clear(label);
	await user.type(label, 'USB-C справа');
	await user.click(dialog.getByRole('button', { name: 'Добавить' }));
	await user.click(button('Сохранить шаблон'));
	const [saved] = save.mock.calls[0]!;
	expect(saved.name).toBe('Ноутбук Pro');
	expect(saved.items.map((i) => [i.label, i.icon])).toEqual([
		['USB-C', 'usb-c'],
		['USB-C справа', 'usb-c']
	]);
	expect(new Set(saved.items.map((i) => i.key)).size).toBe(2);
	expect(saved.items[0]).toEqual({ key: 'usb-c', label: 'USB-C', icon: 'usb-c', group: 'Разъёмы' });
});

it('создаёт свою проверку, не пропускает пустое имя и позволяет выбрать значок', async () => {
	const user = userEvent.setup();
	const save = editor({ id: 'mine', name: 'Студия', items: [] });
	await user.click(button('Свой пункт'));
	const dialog = within(await screen.findByRole('dialog'));
	expect(dialog.getByRole('button', { name: 'Добавить' })).toBeDisabled();
	await user.type(dialog.getByLabelText('Название пункта'), ' Режим сна ');
	await user.click(dialog.getByLabelText('Значок Включение'));
	await user.click(dialog.getByRole('button', { name: 'Добавить' }));
	await user.click(button('Сохранить шаблон'));
	expect(save.mock.calls[0]![0].items).toEqual([
		expect.objectContaining({ label: 'Режим сна', icon: 'power' })
	]);
});

it('сохраняет порядок после перемещения клавишами, правки и удаления, оставляя исходный набор нетронутым', async () => {
	const initial = {
		id: 'copy',
		name: 'Три порта',
		items: ['hdmi', 'usb-a', 'usb-c'].map((key) => catalog.find((i) => i.key === key)!)
	};
	const save = editor(initial);
	const user = userEvent.setup();
	screen.getByLabelText('Переместить „HDMI“').focus();
	await user.keyboard('{ArrowDown}{Tab}');
	await click('Убрать USB-C');
	await click('Изменить HDMI');
	const dialog = within(await screen.findByRole('dialog'));
	await user.type(dialog.getByLabelText('Название пункта'), ' сзади');
	await user.click(dialog.getByRole('button', { name: 'Готово' }));
	await user.click(button('Сохранить шаблон'));
	expect(save.mock.calls[0]![0].items.map((i) => i.label)).toEqual(['USB-A', 'HDMI сзади']);
	expect(initial.items.map((i) => i.label)).toEqual(['HDMI', 'USB-A', 'USB-C']);
});

it('восстанавливает стандартный набор только после подтверждения и сохранения', async () => {
	const save = editor({ id: 'phone', name: 'Изменённый', items: [] });
	await userEvent.click(button('Восстановить стандартный'));
	const dialog = within(await screen.findByRole('alertdialog'));
	await userEvent.click(dialog.getByRole('button', { name: 'Восстановить' }));
	expect(save).not.toHaveBeenCalled();
	await userEvent.click(button('Сохранить шаблон'));
	expect(save.mock.calls[0]![0]).toEqual(builtins.find((t) => t.id === 'phone'));
});

it('рисует порт, масштабирует значки и безопасно показывает неизвестный значок старого набора', async () => {
	const view = render(CheckIcon, { icon: 'hdmi', size: 20 });
	expect(view.container.querySelector('svg[aria-hidden="true"][width="20"] path')).not.toBeNull();
	await view.rerender({ icon: 'constructor', size: 16 });
	expect(view.container.querySelector('svg[aria-hidden="true"][width="16"]')).not.toBeNull();
});

it('в режиме разовой проверки подписывает действие для заказа и отправляет его по Ctrl+Enter', async () => {
	const onsave = vi.fn();
	const template = { id: 'device', name: 'Разово', items: [catalog[0]!] };
	render(
		TemplateEditor,
		{ template, onsave, oncancel: vi.fn(), busy: false, saveLabel: 'Применить к заказу' },
		{ wrapper: Tooltip.Provider }
	);
	expect(button('Применить к заказу')).toBeEnabled();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(onsave).toHaveBeenCalledWith(template);
});

it('в заполненном списке объясняет лимит, добавление доступно после удаления', async () => {
	const initial = { id: 'full', name: 'Длинный', items: catalog.slice(0, 48) };
	editor(initial);
	expect(button('Свой пункт')).toBeDisabled();
	expect(screen.getByLabelText('Добавить HDMI')).toBeDisabled();
	expect(screen.getByText(/Максимум 48 пунктов/)).toBeInTheDocument();
	await click('Убрать Корпус и грани');
	expect(screen.getByLabelText('Добавить HDMI')).toBeEnabled();
});

it('при сохранении для мастерской не помечает правку как локальную', () => {
	render(
		TemplateEditor,
		{
			template: builtins[0]!,
			busy: false,
			onsave: vi.fn(),
			oncancel: vi.fn(),
			saveLabel: 'Сохранить шаблон'
		},
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.queryByText(/только этого заказа/)).toBeNull();
});

it('в настройках привязывает шаблон к модели только при заполнении всех полей', async () => {
	const onsave = vi.fn<(t: ChecklistTemplate) => void>();
	render(
		TemplateEditor,
		{
			template: { id: 'custom', name: 'Тест', items: [catalog[0]!] },
			onsave,
			oncancel: vi.fn(),
			busy: false,
			settings: true
		},
		{ wrapper: Tooltip.Provider }
	);
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Предлагать для модели' }));
	expect(button('Сохранить шаблон')).toBeDisabled();
	const type = (name: RegExp, value: string) =>
		fireEvent.input(screen.getByRole('combobox', { name }), { target: { value } });
	await type(/Тип устройства/, ' Ноутбук ');
	await type(/Бренд/, ' Орион ');
	await type(/Модель/, '    ');
	expect(button('Сохранить шаблон')).toBeDisabled();
	await type(/Модель/, ' Серия 3 ');
	await fireEvent.click(button('Сохранить шаблон'));
	expect(onsave.mock.calls[0]![0].device).toEqual({
		device_type: 'Ноутбук',
		brand: 'Орион',
		model: 'Серия 3'
	});
});

it('показывает текущую привязку при редактировании в настройках и позволяет снять её', async () => {
	const onsave = vi.fn<(t: ChecklistTemplate) => void>();
	const device = { device_type: 'Телефон', brand: 'Орион', model: 'Флагман' };
	render(
		TemplateEditor,
		{
			template: { id: 'mine', name: 'Мой', items: [catalog[0]!], device },
			onsave,
			oncancel: vi.fn(),
			busy: false,
			settings: true
		},
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.getByRole('combobox', { name: /Модель/ })).toHaveValue('Флагман');
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Предлагать для модели' }));
	await fireEvent.click(button('Сохранить шаблон'));
	expect(onsave.mock.calls[0]![0].device).toBeUndefined();
});

it('сохраняет встроенный шаблон без привязки', () => {
	const onsave = vi.fn();
	render(
		TemplateEditor,
		{ template: builtins[0]!, onsave, oncancel: vi.fn(), busy: false, settings: true },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.queryByRole('checkbox', { name: /Предлагать/ })).toBeNull();
});
