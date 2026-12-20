import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import type { StockItem } from '$api/StockItem';
import { createAutosave } from '#lib/orders/autosave.js';
import { stockItem } from './places.test-helper.js';
import { category } from './categories.test-helper.js';
import type { StockConflict, StockEditField, StockValues } from './editor.svelte.js';
import StockFields from './StockFieldsHarness.test-helper.svelte';
import Fields from './StockFields.svelte';

const api = vi.hoisted(() => ({
	stockOriginalText: vi.fn(),
	stockDeviceValues: vi.fn().mockResolvedValue([])
}));
vi.mock('#lib/api/stock.js', () => api);
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => true } }));
vi.mock('#lib/api/orders.js', () => ({
	orderValues: vi.fn().mockResolvedValue(['Z5 Ultra', 'Z5,2'])
}));

it('отделяет цену и порог от характеристик, общий остаток не дублирует в полях', () => {
	api.stockOriginalText.mockResolvedValue({ name: null, note: null });
	const autosave = createAutosave<StockValues>({ save: vi.fn(), delayMs: 600 });
	render(StockFields, {
		item: stockItem({
			balances: [
				{ service_point_id: 1, quantity: 3, unplaced: 3, restock_threshold: null },
				{ service_point_id: 2, quantity: 2, unplaced: 2, restock_threshold: 1 }
			]
		}),
		autosave,
		dictionaries: { part_type: [], device_type: [], brand: [], color: [] }
	});
	expect(screen.queryByRole('textbox', { name: 'Количество' })).toBeNull();
	const price = within(screen.getByRole('region', { name: 'Цена и закупка' }));
	expect(price.getByRole('textbox', { name: 'Цена' })).toBeEnabled();
	expect(price.getByRole('textbox', { name: 'Докупить при' })).toBeEnabled();
	const part = within(screen.getByRole('region', { name: 'Запчасть' }));
	expect(part.getByRole('textbox', { name: 'Наименование' })).toBeEnabled();
	expect(part.getByRole('textbox', { name: 'Модель' })).toBeEnabled();
	expect(screen.getByRole('heading', { name: 'Совместимость' })).toBeVisible();
	expect(screen.getByRole('textbox', { name: 'Примечание' })).toBeEnabled();
	autosave.dispose();
});

it('показывает путь категории при конфликте, включая снятие категории', async () => {
	api.stockOriginalText.mockResolvedValue({ name: null, note: null });
	const autosave = createAutosave<StockValues>({ save: vi.fn(), delayMs: 600 });
	const props = {
		item: stockItem({ category_id: 2 }),
		autosave,
		categories: [category(1, null, 'Телефоны'), category(2, 1, 'Дисплеи')],
		dictionaries: { part_type: [], device_type: [], brand: [], color: [] }
	};
	const { rerender } = render(StockFields, {
		...props,
		conflicts: new Map<StockEditField, StockConflict>([['category_id', { mine: null, theirs: 2 }]])
	});
	const dispute = screen.getByRole('group', { name: /Категория/ });
	expect(dispute).toHaveTextContent(/Телефоны.*Дисплеи/);
	await rerender({ ...props, conflicts: new Map([['category_id', { mine: 2, theirs: null }]]) });
	expect(dispute).toHaveTextContent('Без категории');
	autosave.dispose();
});

it('lets the operator shorten a long name in several saves and read the original after correction', async () => {
	const source = '🧩'.repeat(210);
	api.stockOriginalText.mockResolvedValue({ name: source, note: null });
	const save = vi.fn(async () => {});
	const autosave = createAutosave<StockValues>({ save, delayMs: 600 });
	const item: StockItem = {
		id: 1,
		category_id: null,
		name: source,
		display_name: source,
		part_type: '',
		device_type: '',
		brand: '',
		model: '',
		color: '',
		note: '',
		quantity: 1,
		price: 0,
		restock_threshold: 0,
		compatibility: [],
		needs_restock: false,
		created_at: '2026-12-12T10:00:00',
		updated_at: '2026-12-12T10:00:00',
		version: 1,
		balances: [{ service_point_id: null, quantity: 1, unplaced: 1, restock_threshold: null }],
		places: [],
		unplaced: 1
	};
	const props = {
		item,
		autosave,
		dictionaries: { part_type: [], device_type: [], brand: [], color: [] }
	};
	const { rerender } = render(StockFields, props);
	const input = screen.getByRole('textbox', { name: 'Наименование' });
	expect(screen.getByText(/Знаков сейчас 210/)).toBeVisible();
	await fireEvent.input(input, { target: { value: 'А'.repeat(211) } });
	expect(screen.getByText('Наименование — не длиннее 210 знаков')).toBeVisible();
	const shorter = 'В'.repeat(204);
	await fireEvent.input(input, { target: { value: shorter } });
	await autosave.flush();
	expect(save).toHaveBeenCalledWith({ name: shorter });
	await rerender({ ...props, item: { ...item, name: 'Готово' } });
	await fireEvent.click(await screen.findByText('Исходное наименование из MyWork 2'));
	expect(screen.getByText(source)).toBeVisible();
	expect(api.stockOriginalText).toHaveBeenCalledTimes(1);
	expect(screen.queryByText('Исходное примечание из MyWork 2')).not.toBeInTheDocument();
	autosave.dispose();
});

it('при единственной точке тоже нет автосохранения общего количества', () => {
	api.stockOriginalText.mockResolvedValue({ name: null, note: null });
	const autosave = createAutosave<StockValues>({ save: vi.fn(), delayMs: 600 });
	render(StockFields, {
		item: stockItem({
			balances: [{ service_point_id: 7, quantity: 5, unplaced: 5, restock_threshold: null }]
		}),
		autosave,
		dictionaries: { part_type: [], device_type: [], brand: [], color: [] }
	});
	expect(screen.queryByRole('textbox', { name: 'Количество' })).toBeNull();
	autosave.dispose();
});

it('на сервере без остатков по точкам по-прежнему можно изменить количество', async () => {
	api.stockOriginalText.mockResolvedValue({ name: null, note: null });
	const save = vi.fn(async () => {});
	const autosave = createAutosave<StockValues>({ save, delayMs: 600 });
	const item = stockItem();
	Reflect.deleteProperty(item, 'balances');
	render(StockFields, {
		item,
		autosave,
		dictionaries: { part_type: [], device_type: [], brand: [], color: [] }
	});
	const count = screen.getByRole('textbox', { name: 'Количество' });
	await fireEvent.input(count, { target: { value: '4' } });
	await autosave.flush();
	expect(save).toHaveBeenCalledWith({ quantity: 4 });
	autosave.dispose();
});

const extra = { brand: 'Лира', model: 'Z4' };
function compatibilityFields(readonly = false) {
	api.stockOriginalText.mockResolvedValue({ name: null, note: null });
	const save = vi.fn(async () => {});
	const autosave = createAutosave<StockValues>({ save, delayMs: 600 });
	const props = {
		item: stockItem({ brand: 'Лира', model: 'Z3', compatibility: [extra] }),
		autosave,
		readonly,
		dictionaries: { brand: ['Лира'], color: [], part_type: [], device_type: [] }
	};
	return { save, autosave, props };
}

it('перед уходом сохраняет модели через запятую без отдельного подтверждения', async () => {
	const ui = userEvent.setup();
	const { save, autosave, props } = compatibilityFields();
	const { component } = render(Fields, props, { wrapper: Tooltip.Provider });
	await ui.click(screen.getByRole('button', { name: 'Добавить модель для Лира' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'A515, A525');
	expect(component.hasPending()).toBe(true);
	expect(component.commitPending()).toBe(true);
	await autosave.flush();
	expect(save).toHaveBeenCalledExactlyOnceWith({
		compatibility: [extra, { brand: 'Лира', model: 'A515' }, { brand: 'Лира', model: 'A525' }]
	});
	autosave.dispose();
});

it('кнопка «Добавить модель» без ввода не мешает уходу', async () => {
	const { save, autosave, props } = compatibilityFields();
	const { component } = render(Fields, props, { wrapper: Tooltip.Provider });
	await userEvent.click(screen.getByRole('button', { name: 'Добавить модель для Лира' }));
	expect(component.hasPending()).toBe(false);
	expect(component.commitPending()).toBe(true);
	await autosave.flush();
	expect(save).not.toHaveBeenCalled();
	autosave.dispose();
});

it('не закрывает незаполненный бренд с набранной моделью и возвращает фокус к нему', async () => {
	const ui = userEvent.setup();
	const { save, autosave, props } = compatibilityFields();
	const { component } = render(Fields, props, { wrapper: Tooltip.Provider });
	await ui.click(screen.getByRole('button', { name: 'Добавить бренд' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'A525');
	expect(component.commitPending()).toBe(false);
	expect(screen.getByRole('combobox', { name: 'Совместимый бренд' })).toHaveFocus();
	expect(save).not.toHaveBeenCalled();
	autosave.dispose();
});

it('сохраняет модели через запятую одной правкой без повторов и основной пары', async () => {
	const ui = userEvent.setup();
	const { save, autosave, props } = compatibilityFields();
	render(StockFields, props);
	await ui.click(screen.getByRole('button', { name: 'Добавить модель для Лира' }));
	await ui.type(
		screen.getByRole('combobox', { name: 'Совместимые модели' }),
		'Z5, z3, z4, Z6 Pro, z6  pro'
	);
	await ui.click(screen.getByRole('button', { name: 'Добавить модели' }));
	await autosave.flush();
	expect(save).toHaveBeenCalledTimes(1);
	expect(save).toHaveBeenCalledWith({
		compatibility: [extra, { brand: 'Лира', model: 'Z5' }, { brand: 'Лира', model: 'Z6 Pro' }]
	});
	autosave.dispose();
});

it('выбирает модель из заказов, даже если нет подсказок со склада', async () => {
	const ui = userEvent.setup();
	const { save, autosave, props } = compatibilityFields();
	render(StockFields, props);
	await ui.click(screen.getByRole('button', { name: 'Добавить модель для Лира' }));
	await ui.type(screen.getByRole('combobox', { name: 'Совместимые модели' }), 'Z5');
	await ui.click(await screen.findByText('Z5 Ultra'));
	await ui.click(screen.getByRole('button', { name: 'Добавить модели' }));
	await autosave.flush();
	expect(save).toHaveBeenCalledWith({
		compatibility: [extra, { brand: 'Лира', model: 'Z5 Ultra' }]
	});
	autosave.dispose();
});

it.each([
	{ action: 'сохраняет выбранную подсказку с запятой целиком', manual: null, expected: ['Z5,2'] },
	{
		action: 'после ручной замены выбранной подсказки разбирает новый список',
		manual: 'X2, X3',
		expected: ['X2', 'X3']
	},
	{
		action: 'после очистки разбирает даже заново набранный текст прежней подсказки',
		manual: 'Z5,2',
		expected: ['Z5', '2']
	}
])('$action', async ({ manual, expected }) => {
	const ui = userEvent.setup();
	const { save, autosave, props } = compatibilityFields();
	render(StockFields, props);
	await ui.click(screen.getByRole('button', { name: 'Добавить модель для Лира' }));
	const input = screen.getByRole('combobox', { name: 'Совместимые модели' });
	await ui.type(input, 'Z5');
	await ui.click(await screen.findByText('Z5,2'));
	expect(input).toHaveValue('Z5,2');
	if (manual !== null) {
		await ui.clear(input);
		await ui.type(input, manual);
	}
	await ui.click(screen.getByRole('button', { name: 'Добавить модели' }));
	await autosave.flush();
	expect(save).toHaveBeenCalledWith({
		compatibility: [extra, ...expected.map((model) => ({ brand: 'Лира', model }))]
	});
	autosave.dispose();
});

it('удаляет дополнительную модель и оставляет основную без кнопки удаления', async () => {
	const ui = userEvent.setup();
	const { save, autosave, props } = compatibilityFields();
	render(StockFields, props);
	expect(screen.queryByRole('button', { name: 'Убрать Лира Z3' })).toBeNull();
	await ui.click(screen.getByRole('button', { name: 'Убрать Лира Z4' }));
	await autosave.flush();
	expect(save).toHaveBeenCalledWith({ compatibility: [] });
	autosave.dispose();
});

it('при просмотре и при конфликте видны модели без команд редактирования', async () => {
	const { autosave, props } = compatibilityFields(true);
	const { rerender } = render(StockFields, props);
	expect(screen.getByText('Z4')).toBeVisible();
	expect(
		screen.queryByRole('button', { name: /Убрать|Добавить бренд|Добавить модель/ })
	).toBeNull();
	const conflicts = new Map<StockEditField, StockConflict>([
		['compatibility', { mine: [extra], theirs: [{ brand: 'Кит', model: 'A9' }] }]
	]);
	await rerender({ ...props, readonly: false, conflicts });
	expect(screen.getByText('Z4')).toBeVisible();
	expect(screen.getByRole('group', { name: /Совместимость/ })).toHaveTextContent('Кит A9');
	expect(
		screen.queryByRole('button', { name: /Убрать|Добавить бренд|Добавить модель/ })
	).toBeNull();
	autosave.dispose();
});

it('для старой позиции без списка совместимости явно показывает отсутствие дополнительных моделей', () => {
	const { props, autosave } = compatibilityFields(true);
	const legacy = { ...props.item };
	Reflect.deleteProperty(legacy, 'compatibility');
	render(StockFields, { ...props, item: legacy });
	expect(screen.getByText('Дополнительных моделей нет')).toBeVisible();
	autosave.dispose();
});

it('на старом сервере предлагает обновление и сохраняет модель без правки совместимости', async () => {
	const { props, autosave, save } = compatibilityFields();
	const legacy = { ...props.item };
	Reflect.deleteProperty(legacy, 'compatibility');
	render(StockFields, { ...props, item: legacy });
	expect(
		screen.queryAllByRole('button', { name: /Убрать|Добавить бренд|Добавить модель/ })
	).toHaveLength(0);
	expect(screen.getByText(/обновите сервер/i)).toBeVisible();
	const model = screen.getByRole('textbox', { name: 'Модель' });
	await fireEvent.input(model, { target: { value: 'Z9' } });
	await autosave.flush();
	expect(save).toHaveBeenCalledWith({ model: 'Z9' });
	autosave.dispose();
});

it('при пустом списке от нового сервера разрешает добавлять пары', () => {
	const { props, autosave } = compatibilityFields();
	render(StockFields, { ...props, item: { ...props.item, compatibility: [] } });
	expect(screen.getByRole('button', { name: 'Добавить бренд' })).toBeEnabled();
	expect(screen.queryByText(/обновите сервер/i)).toBeNull();
	autosave.dispose();
});
