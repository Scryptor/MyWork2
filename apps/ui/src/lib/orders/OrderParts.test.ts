import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import type { OrderPart } from '$api/OrderPart';
import { ApiError } from '#lib/api/client.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from './editor.svelte.js';
import { createOrderParts } from './parts.svelte.js';

const toast = vi.hoisted(() => ({ show: vi.fn() }));
vi.mock('#lib/ui/toast/toast.svelte.js', () => ({ toast }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: () => true, points: [{ id: 2, name: 'Север', archived: true }] }
}));
vi.mock('#lib/api/stock.js', () => ({ listStock: vi.fn(), getStockItem: vi.fn() }));

import OrderParts from './OrderParts.svelte';
import type { OrderPartsState } from './parts.svelte.js';

const part: OrderPart = {
	id: 3,
	stock_item_id: 5,
	service_point_id: null,
	item_exists: true,
	name: 'Дисплей',
	price: 100_000,
	quantity: 2,
	sum: 200_000,
	added_by_name: 'Админ',
	added_at: '2026-11-24T10:00:00',
	legacy: false,
	places: []
};

beforeEach(() => vi.clearAllMocks());

it('при получении сохраняет название из архива, при снятии отметки убирает его', async () => {
	const ui = userEvent.setup();
	const api = {
		getOrder: vi.fn(),
		changeStatus: vi.fn(),
		updateOrder: vi.fn(async (id, version, patch) => order(id, { ...patch, version: version + 1 }))
	};
	const editor = createOrderEditor(
		order(7, { client_part_info: { pending: true, name: 'Снятая с выбора деталь' } }),
		{ api, emit: () => {} }
	);
	render(OrderParts, { parts: createOrderParts(7), editor, panel: true, clientParts: ['Дисплей'] });
	const toggle = screen.getByRole('button', { name: 'Запчасти' });
	expect(toggle).toHaveAttribute('aria-expanded', 'true');
	expect(screen.getByRole('radio', { name: 'Клиент сам заказал' })).toBeChecked();
	expect(screen.getByRole('combobox', { name: 'Запчасть клиента' })).toHaveTextContent(
		'Снятая с выбора деталь'
	);
	expect(screen.queryByText('Запчастей пока нет')).toBeNull();
	await ui.click(screen.getByRole('radio', { name: 'Клиент уже принёс' }));
	await editor.flush();
	expect(editor.order.client_part_info).toEqual({ pending: false, name: 'Снятая с выбора деталь' });
	await ui.click(screen.getByRole('radio', { name: 'Нет' }));
	await editor.flush();
	expect(editor.order.client_part_info).toBeNull();
	expect(screen.queryByRole('combobox', { name: 'Запчасть клиента' })).toBeNull();
	editor.dispose();
});

it('в удалённом заказе видна запчасть клиента без возможности её менять', () => {
	const editor = createOrderEditor(
		order(7, {
			deleted_at: '2026-12-01T10:00:00',
			client_part_info: { pending: false, name: 'Аккумулятор' },
			client_part: 'Аккумулятор'
		})
	);
	render(OrderParts, { parts: createOrderParts(7), editor });
	expect(screen.getByText(/Аккумулятор/)).toBeVisible();
	expect(screen.queryByRole('radio')).toBeNull();
	expect(screen.queryByText('Запчастей пока нет')).toBeNull();
	expect(screen.queryByRole('button', { name: 'Добавить со склада' })).toBeNull();
	editor.dispose();
});

it('показывает исходную точку списания перед возвратом даже после её архивации', async () => {
	const parts: OrderPartsState = {
		parts: [{ ...part, service_point_id: 2 }],
		total: part.sum,
		loading: false,
		error: null,
		adding: false,
		revision: 0,
		isReturning: () => false,
		load: vi.fn(),
		add: vi.fn(),
		giveBack: vi.fn(),
		detach: vi.fn()
	};
	render(OrderParts, { parts, pointId: 1, editor: createOrderEditor(order(1)) });
	expect(screen.getByRole('listitem')).toHaveTextContent('Север (в архиве)');
	await userEvent.click(screen.getByRole('button', { name: /Вернуть на склад/ }));
	expect(await screen.findByRole('alertdialog')).toHaveTextContent('Север (в архиве)');
});
it('в панели пустой раздел запчастей раскрывается с клавиатуры, списание и ошибка видны сразу', async () => {
	const parts: OrderPartsState = {
		parts: [],
		total: 0,
		loading: false,
		error: null,
		adding: false,
		revision: 0,
		isReturning: () => false,
		load: vi.fn(),
		add: vi.fn(),
		giveBack: vi.fn(),
		detach: vi.fn()
	};
	const { rerender } = render(OrderParts, {
		parts,
		panel: true,
		editor: createOrderEditor(order(1))
	});
	const toggle = screen.getByRole('button', { name: 'Запчасти' });
	expect(toggle).toHaveAttribute('aria-expanded', 'false');
	expect(screen.queryByRole('button', { name: 'Добавить со склада' })).toBeNull();
	toggle.focus();
	await userEvent.keyboard('{Enter}');
	expect(screen.getByRole('button', { name: 'Добавить со склада' })).toBeVisible();
	await userEvent.click(toggle);
	await rerender({ parts: { ...parts, parts: [part], total: part.sum } });
	expect(screen.getByRole('listitem')).toHaveTextContent('Дисплей');
	await userEvent.click(toggle);
	expect(screen.queryByRole('listitem')).toBeNull();
	await rerender({ parts: { ...parts, error: 'Нет связи' } });
	expect(screen.getByRole('alert')).toHaveTextContent('Нет связи');
});

it.each([
	[new ApiError(0, 'network', 'Нет связи', null), 'Нет связи'],
	[
		new ApiError(422, 'validation', 'Проверьте введённые данные', {
			code: 'validation',
			message: 'Проверьте введённые данные',
			fields: [{ field: 'quantity', code: 'out_of_range', message: 'Превышен предел остатка' }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		}),
		'Превышен предел остатка'
	]
])('при отказе в возврате видна причина, строка остаётся в заказе (%s)', async (error, reason) => {
	const ui = userEvent.setup();
	const giveBack = vi.fn().mockRejectedValue(error);
	const parts: OrderPartsState = {
		parts: [part],
		total: 200_000,
		loading: false,
		error: null,
		adding: false,
		revision: 0,
		isReturning: () => false,
		load: async () => {},
		add: async () => {},
		giveBack,
		detach: () => {}
	};
	render(OrderParts, { parts, editor: createOrderEditor(order(1)) });
	await ui.click(screen.getByRole('button', { name: /Вернуть на склад/ }));
	await ui.click(await screen.findByRole('button', { name: /^Вернуть$/ }));
	expect(giveBack).toHaveBeenCalledWith(3);
	await vi.waitFor(() =>
		expect(toast.show).toHaveBeenCalledWith(
			expect.objectContaining({ message: `Не удалось вернуть: ${reason}`, tone: 'danger' })
		)
	);
	expect(screen.getByText(/Дисплей/)).toBeInTheDocument();
});
