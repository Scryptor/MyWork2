import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import type { StockItem } from '$api/StockItem';
import { createAutosave } from '#lib/orders/autosave.js';
import { stockItem } from './places.test-helper.js';
import { category } from './categories.test-helper.js';
import type { StockConflict, StockEditField, StockValues } from './editor.svelte.js';
import StockFields from './StockFieldsHarness.test-helper.svelte';

const api = vi.hoisted(() => ({ stockOriginalText: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);

it('при двух источниках только показывает общий остаток и разрешает править общий порог', () => {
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
	const count = screen.getByRole('textbox', { name: 'Количество' });
	expect(count).toBeDisabled();
	expect(count).toHaveValue('5');
	expect(screen.getByRole('textbox', { name: 'Докупить при' })).toBeEnabled();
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

it('у привязанного остатка правка количества всегда требует подтверждения точки и версии', () => {
	api.stockOriginalText.mockResolvedValue({ name: null, note: null });
	const autosave = createAutosave<StockValues>({ save: vi.fn(), delayMs: 600 });
	render(StockFields, {
		item: stockItem({
			balances: [{ service_point_id: 7, quantity: 5, unplaced: 5, restock_threshold: null }]
		}),
		autosave,
		dictionaries: { part_type: [], device_type: [], brand: [], color: [] }
	});
	expect(screen.getByRole('textbox', { name: 'Количество' })).toBeDisabled();
	autosave.dispose();
});
