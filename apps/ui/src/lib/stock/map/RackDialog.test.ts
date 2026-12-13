import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { rack } from '../places.test-helper.js';

const api = vi.hoisted(() => ({ createStockRack: vi.fn(), updateStockRack: vi.fn() }));
vi.mock('#lib/api/stock.js', () => api);

import Harness from './RackDialogHarness.test-helper.svelte';

const refusal = (status: number, code: 'conflict' | 'validation', message: string, fields = []) =>
	new ApiError(status, code, message, {
		code,
		message,
		fields,
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

const current = { ...rack(4, 'B', 3, 5), label: 'Дисплеи' };

beforeEach(() => vi.clearAllMocks());

describe('RackDialog', () => {
	it('shows the name of the current archived point and keeps it when renaming the rack', async () => {
		const ui = userEvent.setup();
		const rack = { ...current, service_point_id: 2 };
		const points = [
			...POINTS,
			{ id: 3, name: 'Филиал', address: '', hours: '', phone: '', sort_order: 3, archived: true }
		];
		api.updateStockRack.mockResolvedValue({ ...rack, label: 'Экраны' });
		render(Harness, { rack, points });
		const point = screen.getByRole('combobox', { name: 'Точка' });
		expect(point).toHaveTextContent('Склад (в архиве)');
		point.focus();
		await ui.keyboard('{Enter}');
		const options = await screen.findAllByRole('option', { hidden: true });
		expect(options.map((option) => option.textContent?.trim())).toEqual([
			'Без точки',
			'Центр',
			'Склад (в архиве)'
		]);
		await ui.keyboard('{Escape}');
		const label = screen.getByRole('textbox', { name: 'Подпись' });
		await ui.clear(label);
		await ui.type(label, 'Экраны');
		await ui.click(screen.getByRole('button', { name: 'Сохранить' }));
		expect(api.updateStockRack).toHaveBeenCalledWith(rack.id, { label: 'Экраны' });
	});

	it('warns when codes will change', async () => {
		const ui = userEvent.setup();
		render(Harness, { rack: current });
		const warning = 'Коды ячеек изменятся — перепечатайте наклейки шкафа';
		expect(screen.queryByText(warning)).toBeNull();
		const perShelf = screen.getByRole('textbox', { name: 'Ячеек на полке' });
		await ui.clear(perShelf);
		await ui.type(perShelf, '1');
		expect(await screen.findByText(warning)).toBeInTheDocument();
		await ui.clear(perShelf);
		await ui.type(perShelf, '6');
		await waitFor(() => expect(screen.queryByText(warning)).toBeNull());
	});

	it('shows the refusal of an occupied rack', async () => {
		const ui = userEvent.setup();
		api.updateStockRack.mockRejectedValue(
			refusal(409, 'conflict', 'В ячейках B-3-5, B-3-4 лежат запчасти')
		);
		render(Harness, { rack: current });
		await ui.clear(screen.getByRole('textbox', { name: 'Подпись' }));
		await ui.type(screen.getByRole('textbox', { name: 'Подпись' }), 'Х');
		await ui.click(screen.getByRole('button', { name: 'Сохранить' }));
		const alert = await screen.findByRole('alert');
		expect(alert).toHaveTextContent('В ячейках B-3-5, B-3-4 лежат запчасти');
		expect(screen.getByRole('dialog')).toBeInTheDocument();
		expect(screen.getByTestId('open')).toHaveTextContent('true');
	});

	it('keeps a refused field under its field', async () => {
		const ui = userEvent.setup();
		api.updateStockRack.mockRejectedValue(
			refusal(422, 'validation', 'Неверно', [
				{ field: 'code', code: 'duplicate', message: 'x' }
			] as never)
		);
		render(Harness, { rack: current });
		await ui.type(screen.getByRole('textbox', { name: 'Код' }), '2');
		await ui.click(screen.getByRole('button', { name: 'Сохранить' }));
		expect(await screen.findByText('Шкаф с таким кодом уже есть')).toBeInTheDocument();
		expect(screen.getByTestId('open')).toHaveTextContent('true');
	});

	it('sends only what changed', async () => {
		const ui = userEvent.setup();
		const saved = { ...current, label: 'Экраны' };
		api.updateStockRack.mockResolvedValue(saved);
		const onsaved = vi.fn();
		render(Harness, { rack: current, onsaved });
		const label = screen.getByRole('textbox', { name: 'Подпись' });
		await ui.clear(label);
		await ui.type(label, 'Экраны');
		await ui.click(screen.getByRole('button', { name: 'Сохранить' }));
		await waitFor(() => expect(api.updateStockRack).toHaveBeenCalledWith(4, { label: 'Экраны' }));
		expect(onsaved).toHaveBeenCalledWith(saved);
	});

	it('sends the whole rack when it is new', async () => {
		const ui = userEvent.setup();
		api.createStockRack.mockResolvedValue(current);
		render(Harness, {});
		await ui.type(screen.getByRole('textbox', { name: 'Код' }), 'C');
		await ui.click(screen.getByRole('button', { name: 'Добавить' }));
		await waitFor(() =>
			expect(api.createStockRack).toHaveBeenCalledWith({
				code: 'C',
				label: '',
				shelves: 1,
				cells_per_shelf: 1,
				service_point_id: null
			})
		);
	});
});

describe('Перенос шкафа на другую точку', () => {
	const occupied = {
		...current,
		cells: current.cells.map((c) => ({ ...c, positions: 1 }))
	};
	const picker = () => screen.getByRole('combobox', { name: 'Точка' });
	async function choose(ui: ReturnType<typeof userEvent.setup>, label: string) {
		const field = picker();
		field.focus();
		await ui.keyboard('{Enter}');
		const options = await screen.findAllByRole('option', { hidden: true });
		await ui.click(options.find((o) => o.textContent?.trim() === label)!);
		await waitFor(() => expect(field).toHaveTextContent(label));
	}
	it('требует подтвердить перенос запчастей и сбрасывает согласие при смене точки', async () => {
		const ui = userEvent.setup();
		api.updateStockRack.mockResolvedValue(occupied);
		render(Harness, { rack: occupied, points: POINTS });
		const save = screen.getByRole('button', { name: 'Сохранить' });
		expect(screen.queryByRole('checkbox')).toBeNull();
		await choose(ui, 'Центр');
		expect(await screen.findByText(/Все запчасти в шкафу.*Центр/)).toBeInTheDocument();
		expect(save).toBeDisabled();
		// В фокусе списка Enter повторно раскрывает его даже с Ctrl.
		// Сочетание для отправки формы проверяем из текстового поля.
		screen.getByRole('textbox', { name: 'Подпись' }).focus();
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(api.updateStockRack).not.toHaveBeenCalled();
		expect(picker()).toHaveAttribute('aria-expanded', 'false');
		await ui.click(screen.getByRole('checkbox', { name: 'Перенести содержимое шкафа' }));
		await choose(ui, 'Без точки');
		expect(screen.queryByRole('checkbox')).toBeNull();
		await choose(ui, 'Центр');
		expect(save).toBeDisabled();
		await ui.click(screen.getByRole('checkbox', { name: 'Перенести содержимое шкафа' }));
		await ui.click(save);
		expect(api.updateStockRack).toHaveBeenCalledWith(current.id, {
			service_point_id: 1,
			move_contents: true
		});
	});

	it('запрашивает подтверждение, если запчасти появились после открытия пустого шкафа', async () => {
		const ui = userEvent.setup();
		render(Harness, { rack: current, points: POINTS });
		api.updateStockRack
			.mockRejectedValueOnce(
				refusal(422, 'validation', 'Неверно', [
					{ field: 'move_contents', code: 'required', message: 'x' }
				] as never)
			)
			.mockResolvedValue(current);
		await choose(ui, 'Центр');
		const save = screen.getByRole('button', { name: 'Сохранить' });
		await ui.click(save);
		expect(api.updateStockRack).toHaveBeenCalledWith(current.id, { service_point_id: 1 });
		const approve = await screen.findByRole('checkbox', { name: 'Перенести содержимое шкафа' });
		expect(approve).not.toBeChecked();
		expect(save).toBeDisabled();
		await ui.click(approve);
		await ui.click(save);
		expect(api.updateStockRack).toHaveBeenLastCalledWith(current.id, {
			service_point_id: 1,
			move_contents: true
		});
	});
});
