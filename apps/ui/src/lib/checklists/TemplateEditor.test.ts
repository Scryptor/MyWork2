import { render, screen, within, fireEvent } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import userEvent from '@testing-library/user-event';
import { beforeAll, expect, it, vi } from 'vitest';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import { display } from '#lib/design/prefs.svelte.js';
import { orderValues } from '#lib/api/orders.js';
import { builtins, catalog } from './catalog.js';
import { portPositions } from './positions.js';
import TemplateEditor from './TemplateEditor.svelte';
import CheckIcon from './CheckIcon.svelte';

vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn(async () => []) }));
const listDictionary = vi.hoisted(() =>
	vi.fn(async (kind: string) => [{ id: 1, value: kind === 'brand' ? 'Орион' : 'Смартфон' }])
);
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary, dictionaryUsage: vi.fn() }));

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
	expect(saved.items[0]).toEqual({
		key: expect.any(String),
		label: 'USB-C',
		icon: 'usb-c',
		group: 'Разъёмы'
	});
	expect(saved.items[0]!.key).not.toBe('usb-c');
});

it.each([
	[1, 2, 3],
	[2, 3, 1]
])(
	'при копировании USB-C № %i рядом с № %i даёт копии свободный номер %i на той же стороне',
	async (first, second, free) => {
		const items = [first, second].map((number) => ({
			key: 'port-' + number,
			label: 'USB-C · слева ' + number,
			icon: 'usb-c',
			group: 'Разъёмы',
			position: { side: 'left' as const, offset: number * 2000 }
		}));
		const save = editor({ id: 'my', name: 'Порты', items });
		await click('Копировать USB-C · слева ' + first);
		await fireEvent.click(
			within(await screen.findByRole('dialog')).getByRole('button', { name: 'Добавить' })
		);
		await fireEvent.click(button('Сохранить шаблон'));
		const saved = save.mock.calls[0]![0].items;
		const copy = saved[1]!;
		expect(copy.label).toBe('USB-C · слева ' + free);
		expect(copy.position).toBeUndefined();
		expect(portPositions(saved).get(copy.key)?.side).toBe('left');
		expect(new Set(saved.map((i) => i.key)).size).toBe(3);
		expect([saved[0], saved[2]]).toEqual(items);
	}
);

it('создаёт свою проверку, не пропускает пустое имя и позволяет выбрать значок', async () => {
	const user = userEvent.setup();
	const save = editor({ id: 'mine', name: 'Студия', items: [] });
	await user.click(button('Свой пункт'));
	const dialog = within(await screen.findByRole('dialog'));
	expect(dialog.getByRole('button', { name: 'Добавить' })).toBeDisabled();
	await user.type(dialog.getByLabelText('Название пункта'), ' Режим сна ');
	expect(dialog.getByText('Значок пункта')).toBeVisible();
	expect(dialog.getByText('Галочка в круге')).toBeVisible();
	expect(dialog.queryByLabelText('Значок Включение')).toBeNull();
	await user.click(dialog.getByRole('button', { name: 'Изменить' }));
	const palette = within(await screen.findByRole('dialog', { name: 'Выберите значок' }));
	expect(palette.getByRole('heading', { name: 'Питание' })).toBeVisible();
	expect(
		palette.getByRole('button', { name: 'Значок Галочка в круге', pressed: true })
	).toBeVisible();
	await user.click(palette.getByRole('button', { name: 'Значок Включение' }));
	expect(dialog.getByText('Включение')).toBeVisible();
	expect(dialog.getByLabelText('Название пункта')).toHaveValue(' Режим сна ');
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
		{
			template,
			onsave,
			oncancel: vi.fn(),
			busy: false,
			local: true,
			saveLabel: 'Применить к заказу'
		},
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

it('при сохранении для мастерской меняет название того же шаблона', async () => {
	const template = builtins[0]!;
	const onsave = vi.fn();
	render(
		TemplateEditor,
		{ template, busy: false, onsave, oncancel: vi.fn(), saveLabel: 'Сохранить шаблон' },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.queryByRole('button', { name: 'Применить к заказу' })).toBeNull();
	await fireEvent.input(screen.getByLabelText('Название шаблона'), {
		target: { value: ' Проверка ' }
	});
	await fireEvent.click(button('Сохранить шаблон'));
	expect(onsave).toHaveBeenCalledExactlyOnceWith({ ...template, name: 'Проверка' });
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

it('сохраняет встроенный шаблон без привязки', async () => {
	const onsave = vi.fn();
	render(
		TemplateEditor,
		{ template: builtins[0]!, onsave, oncancel: vi.fn(), busy: false, settings: true },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.queryByRole('checkbox', { name: /Предлагать/ })).toBeNull();
	await fireEvent.click(button('Сохранить шаблон'));
	expect(onsave).toHaveBeenCalledExactlyOnceWith(builtins[0]);
	expect(onsave.mock.calls[0]![0]).not.toHaveProperty('device');
	expect(onsave.mock.calls[0]![0]).not.toHaveProperty('other_devices');
});

const x550 = { device_type: 'Ноутбук', brand: 'Lenovo', model: 'X550' };
const x560 = { ...x550, model: 'X560' };

it('показывает справочники типов и брендов при пустой истории заказов', async () => {
	listDictionary.mockClear();
	linkedEditor();
	const user = userEvent.setup();
	for (const [name, value] of [
		[/Тип устройства/, 'Смартфон'],
		[/Бренд/, 'Орион']
	] as const) {
		const field = screen.getByRole('combobox', { name });
		await user.clear(field);
		await user.type(field, value.slice(0, 2));
		const option = await screen.findByRole('option', { hidden: true });
		expect(option).toHaveTextContent(value);
		await user.click(option);
		expect(field).toHaveValue(value);
	}
	expect(listDictionary).toHaveBeenCalledTimes(2);
});

it('при отказе справочника сохраняет свой текст', async () => {
	listDictionary.mockRejectedValueOnce(new Error()).mockRejectedValueOnce(new Error());
	const save = linkedEditor();
	await fireEvent.input(screen.getByRole('combobox', { name: /Бренд/ }), {
		target: { value: 'Орион' }
	});
	await fireEvent.click(button('Сохранить шаблон'));
	expect(save.mock.calls[0]![0].device?.brand).toBe('Орион');
});

it('прежние подсказки видны до следующего ответа на ввод', async () => {
	vi.mocked(orderValues).mockImplementation(async (key, q) =>
		key === 'brand' && q === 'Le' ? ['Lenovo'] : []
	);
	try {
		linkedEditor();
		const user = userEvent.setup();
		const field = screen.getByRole('combobox', { name: /Бренд/ });
		await user.clear(field);
		await user.type(field, 'Le');
		expect(await screen.findByRole('option', { hidden: true })).toHaveTextContent('Lenovo');
		await user.keyboard('n');
		expect(field).toHaveValue('Len');
		expect(screen.getByRole('option', { hidden: true })).toHaveTextContent('Lenovo');
	} finally {
		vi.mocked(orderValues).mockResolvedValue([]);
	}
});

it('объясняет недоступность добавления копии длинного разъёма', async () => {
	const label = 'А'.repeat(31) + ' · слева';
	editor({
		id: 'mine',
		name: 'Порты',
		items: [{ key: 'one', label, icon: 'usb-c', group: 'Разъёмы' }]
	});
	await click('Копировать ' + label);
	const dialog = within(await screen.findByRole('dialog'));
	const add = dialog.getByRole('button', { name: 'Добавить' });
	expect(add).toBeDisabled();
	expect(dialog.getByText(/Сократите название пункта/)).toBeVisible();
	await fireEvent.input(dialog.getByLabelText('Название пункта'), {
		target: { value: 'А'.repeat(30) }
	});
	expect(add).toBeEnabled();
});
function linkedEditor(other_devices?: ChecklistTemplate['other_devices']) {
	const onsave = vi.fn<(t: ChecklistTemplate) => void>();
	render(
		TemplateEditor,
		{
			template: { id: 'my', name: 'Проверка', items: [catalog[0]!], device: x550, other_devices },
			onsave,
			oncancel: vi.fn(),
			busy: false,
			settings: true
		},
		{ wrapper: Tooltip.Provider }
	);
	return onsave;
}

it('добавляет вторую модель, исключая точные повторы без учёта регистра и пробелов', async () => {
	const save = linkedEditor();
	expect(screen.queryByRole('button', { name: 'Добавить модель' })).toBeEnabled();
	await fireEvent.click(button('Добавить модель'));
	expect(button('Сохранить шаблон')).toBeDisabled();
	await fireEvent.input(screen.getByRole('combobox', { name: /Модель/ }), {
		target: { value: ' x550  ' }
	});
	expect(button('Сохранить шаблон')).toBeDisabled();
	expect(screen.getByText(/уже назначена/i)).toBeVisible();
	await fireEvent.input(screen.getByRole('combobox', { name: /Модель/ }), {
		target: { value: ' X560 ' }
	});
	await fireEvent.click(button('Сохранить шаблон'));
	expect(save.mock.calls[0]![0]).toMatchObject({ device: x550, other_devices: [x560] });
});

it('удаление первого назначения делает основным оставшееся', async () => {
	const save = linkedEditor([x560]);
	expect(screen.queryByRole('button', { name: 'Убрать модель Lenovo X550' })).toBeEnabled();
	await fireEvent.click(button('Убрать модель Lenovo X550'));
	await fireEvent.click(button('Сохранить шаблон'));
	const value = save.mock.calls[0]![0];
	expect(value.device).toEqual(x560);
	expect(value.other_devices).toBeUndefined();
});

it('на узком экране различает одноимённые модели разных типов и редактирует выбранную', async () => {
	const narrow = vi.spyOn(display, 'narrow', 'get').mockReturnValue(true);
	try {
		const tablet = { ...x550, device_type: 'Планшет' };
		const save = linkedEditor([tablet]);
		const models = screen.queryAllByRole('button', { name: /^(Планшет|Ноутбук) · Lenovo X550$/ });
		expect(models).toHaveLength(2);
		await fireEvent.click(button('Планшет · Lenovo X550'));
		expect(screen.getByRole('combobox', { name: /Тип устройства/ })).toHaveValue('Планшет');
		await fireEvent.input(screen.getByRole('combobox', { name: /Модель/ }), {
			target: { value: 'X555' }
		});
		await fireEvent.click(button('Сохранить шаблон'));
		expect(save.mock.calls[0]![0]).toMatchObject({
			device: x550,
			other_devices: [{ ...tablet, model: 'X555' }]
		});
	} finally {
		narrow.mockRestore();
	}
});

it('при разовой правке сохраняет силуэт, положение и все назначения', async () => {
	const onsave = vi.fn();
	const port = {
		key: 'first',
		label: 'HDMI · слева',
		group: 'Разъёмы',
		icon: 'hdmi',
		position: { side: 'left' as const, offset: 122 }
	};
	const template = {
		id: 'local',
		name: 'Проверка',
		items: [port],
		device: x550,
		other_devices: [x560],
		outline: 'tablet' as const
	};
	render(
		TemplateEditor,
		{ template, onsave, oncancel: vi.fn(), busy: false, local: true },
		{ wrapper: Tooltip.Provider }
	);
	await click('Изменить HDMI · слева');
	await fireEvent.click(
		within(await screen.findByRole('dialog')).getByRole('button', { name: 'Готово' })
	);
	await fireEvent.click(button('Сохранить шаблон'));
	expect(onsave).toHaveBeenCalledWith(template);
});

it('после удаления и повторного добавления гнезда выделяет другой ключ', async () => {
	const save = editor({ id: 'my', name: 'Порты', items: [catalog.find((i) => i.key === 'hdmi')!] });
	await click('Убрать HDMI');
	await click('Добавить HDMI');
	await fireEvent.click(button('Сохранить шаблон'));
	expect(save.mock.calls[0]![0].items[0]!.key).not.toBe('hdmi');
});
