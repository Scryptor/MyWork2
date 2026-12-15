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

const placed: ChecklistItem = {
	...item,
	label: 'USB-A · слева',
	position: { side: 'left', offset: 5000 }
};
const marker = 'Переместить USB-A · слева';

it('первый Esc отменяет сдвиг с фокусом на маркере, следующий закрывает диалог', async () => {
	const onclose = vi.fn();
	render(
		PortPositions,
		{ item: placed, items: [placed], outline: 'laptop', onapply: vi.fn(), onclose },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	const pin = button(marker);
	pin.focus();
	await fireEvent.keyDown(pin, { key: 'Enter' });
	expect(screen.queryByRole('button', { name: 'Подтвердить перемещение' })).toBeNull();
	await fireEvent.keyDown(pin, { key: 'ArrowUp' });
	expect(button('Подтвердить перемещение')).toBeVisible();
	await fireEvent.keyDown(pin, { key: 'Escape' });
	expect(onclose).not.toHaveBeenCalled();
	expect(button('Применить')).toBeDisabled();
	expect(pin).toHaveFocus();
	await fireEvent.keyDown(pin, { key: 'Escape' });
	expect(onclose).toHaveBeenCalledOnce();
});

it('принимает сдвиг отдельно от сохранения расположения, общая отмена сохраняет исходные данные', async () => {
	const onapply = vi.fn();
	render(
		PortPositions,
		{ item: placed, items: [placed], outline: 'speaker', onapply, onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	await click(marker);
	await click('Сдвинуть вверх');
	await click('Подтвердить перемещение');
	expect(button('Применить')).toBeEnabled();
	await click('Отмена');
	expect(onapply).not.toHaveBeenCalled();
	expect(placed.position?.offset).toBe(5000);
});

it('возвращает выбранный силуэт и точную координату без смены названия', async () => {
	const onapply = vi.fn();
	render(
		PortPositions,
		{ item: placed, items: [placed], outline: 'laptop', onapply, onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	const pin = button(marker);
	await fireEvent.keyDown(pin, { key: 'ArrowUp', shiftKey: true });
	await fireEvent.keyDown(pin, { key: 'Enter' });
	expect(onapply).not.toHaveBeenCalled();
	await click('Применить');
	const [updated, outline] = onapply.mock.calls[0]!;
	expect(outline).toBe('laptop');
	expect(updated[0]).toMatchObject({ key: placed.key, label: 'USB-A · слева' });
	expect(updated[0].position.offset).toBeGreaterThan(5000);
});

it.each(['слева', 'справа'])(
	'не переносит общий ответ при разделении через «+ слева» и «+ %s»',
	async (side) => {
		const onapply = vi.fn();
		render(
			PortPositions,
			{ item, items: [item], onapply, onclose: vi.fn() },
			{ wrapper: Tooltip.Provider }
		);
		await screen.findByRole('dialog');
		await click('Добавить слева');
		await click('Добавить ' + side);
		await click('Применить');
		expect(onapply.mock.calls[0]![0].map((i: ChecklistItem) => i.key)).not.toContain(item.key);
	}
);

it('редактирование подписи того же гнезда сохраняет положение и его печатную часть', async () => {
	const { default: CheckItemDialog } = await import('./CheckItemDialog.svelte');
	const onsave = vi.fn();
	render(
		CheckItemDialog,
		{ item: placed, items: [placed], onsave, onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	await fireEvent.input(screen.getByLabelText('Название пункта'), {
		target: { value: 'Сервисный USB' }
	});
	await click('Готово');
	expect(onsave.mock.calls[0]![0]).toEqual({ ...placed, label: 'Сервисный USB · слева' });
});

it('схема проверки показывает статус, раздельные поверхности и не начинает перемещение', async () => {
	const { default: PortMap } = await import('./PortMap.svelte');
	const onselect = vi.fn();
	const top = { ...item, key: 'top', label: 'USB-A · сверху' };
	const custom = { ...item, key: 'dock', label: 'Док' };
	render(PortMap, {
		items: [placed, top, custom],
		outline: 'laptop',
		onselect,
		results: [{ key: placed.key, status: 'defect', note: 'Люфт' }]
	});
	await click('Показать USB-A · слева · Дефект');
	expect(onselect).toHaveBeenLastCalledWith(placed.key);
	expect(screen.getByText('Сверху')).toBeVisible();
	expect(screen.getByText('Без расположения')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Сдвинуть вверх' })).toBeNull();
	await click('Показать Док');
	expect(onselect).toHaveBeenLastCalledWith('dock');
});

it('вверху редактора видно выбранную сторону и номер даже при выборе из списка', async () => {
	const second = {
		...placed,
		key: 'second',
		label: 'USB-A · слева 2',
		position: { side: 'left', offset: 8500 }
	} satisfies ChecklistItem;
	render(
		PortPositions,
		{ item: placed, items: [placed, second], onapply: vi.fn(), onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	await click('USB-A · слева 2');
	expect(screen.getByRole('heading', { name: 'USB-A · слева 2' })).toBeVisible();
	expect(button('Переместить USB-A · слева 2')).toHaveAttribute('aria-pressed', 'true');
});

it('смена масштаба после выбора точки не запускает сдвиг и подтверждение', async () => {
	const { prefs } = await import('#lib/design/prefs.svelte.js');
	const { tick } = await import('svelte');
	const initial = prefs.value.scale;
	try {
		render(
			PortPositions,
			{ item: placed, items: [placed], outline: 'laptop', onapply: vi.fn(), onclose: vi.fn() },
			{ wrapper: Tooltip.Provider }
		);
		await screen.findByRole('dialog');
		await click(marker);
		prefs.set({ scale: 1.5 });
		await tick();
		expect(screen.queryByRole('button', { name: 'Подтвердить перемещение' })).toBeNull();
		expect(button('Применить')).toBeDisabled();
	} finally {
		prefs.set({ scale: initial });
	}
});

it('открывает выбранное из списка гнездо для перемещения без повторного поиска на рисунке', async () => {
	const other = { ...item, key: 'jack', icon: 'jack', label: 'Аудио · справа' };
	render(
		PortPositions,
		{ item: placed, items: [placed, other], outline: 'laptop', onapply: vi.fn(), onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	await click('Аудио · справа');
	expect(button('Переместить Аудио · справа')).toHaveFocus();
	await click('Сдвинуть вверх');
	await click('Подтвердить перемещение');
	expect(button('Применить')).toBeEnabled();
});

it('не совмещает копию с точной координатой исходного гнезда', async () => {
	const { default: CheckItemDialog } = await import('./CheckItemDialog.svelte');
	const onsave = vi.fn();
	const copy = { ...placed, key: 'copy', label: 'USB-A · слева 2' };
	render(
		CheckItemDialog,
		{ item: copy, items: [placed], onsave, onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	await screen.findByRole('dialog');
	expect(screen.getByText(/В чек-листе — USB-A · слева 2/)).toBeVisible();
	await click('Добавить');
	expect(onsave.mock.calls[0]![0]).toEqual({ ...item, key: 'copy', label: 'USB-A · слева 2' });
});

it.each(['pointercancel', 'lostpointercapture'])(
	'%s при смене гнезда возвращает фокус, подпись и управление стрелками к исходной точке',
	async (event) => {
		const other: ChecklistItem = {
			...item,
			key: 'jack',
			icon: 'jack',
			label: 'Аудио · справа',
			position: { side: 'right', offset: 5000 }
		};
		const onapply = vi.fn();
		render(
			PortPositions,
			{ item: placed, items: [placed, other], outline: 'laptop', onapply, onclose: vi.fn() },
			{ wrapper: Tooltip.Provider }
		);
		await screen.findByRole('dialog');
		const first = button(marker);
		const second = button('Переместить Аудио · справа');
		// В jsdom нет захвата указателя. События движения и потери захвата отправляем явно.
		second.setPointerCapture ??= () => {};
		await fireEvent.keyDown(first, { key: 'Enter' });
		const pointer = {
			isPrimary: true,
			pointerId: 7,
			button: 0,
			clientX: 420,
			clientY: 127,
			bubbles: true
		};
		await fireEvent.pointerDown(second, pointer);
		await fireEvent.pointerMove(second, { ...pointer, clientY: 96 });
		expect(second).toHaveFocus();
		expect(second).toHaveAttribute('aria-pressed', 'true');
		await fireEvent(second, new PointerEvent(event, pointer));
		expect(first).toHaveFocus();
		expect(first).toHaveAttribute('aria-pressed', 'true');
		expect(screen.getByRole('heading', { name: placed.label })).toBeVisible();
		expect(button('Применить')).toBeDisabled();
		await click('Сдвинуть вверх');
		await click('Подтвердить перемещение');
		await click('Применить');
		const [updated] = onapply.mock.calls[0]!;
		expect(updated[0].position.offset).toBeGreaterThan(5000);
		expect(updated[1]).toEqual(other);
	}
);

it.each([
	['iec', 4, 20],
	['rj45', 4, 19]
] as const)(
	'у %s высота кнопки и центр рисунка соответствуют вертикальным границам гнезда',
	async (icon, low, high) => {
		const { default: PortMap } = await import('./PortMap.svelte');
		const port = { ...placed, icon };
		render(PortMap, { items: [port], outline: 'laptop', onselect: vi.fn() });
		const pin = button('Показать ' + port.label);
		const svg = pin.querySelector('svg')!;
		const [, y, , height] = svg.getAttribute('viewBox')!.split(' ').map(Number);
		const magnitude = Number(svg.getAttribute('height')) / height!;
		const stroke = Number(svg.getAttribute('stroke-width'));
		expect(parseFloat(pin.style.height)).toBeCloseTo((high - low + stroke) * magnitude);
		expect(y! + height! / 2).toBe((low + high) / 2);
	}
);
