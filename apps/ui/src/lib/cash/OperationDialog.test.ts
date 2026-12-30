import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { clearToken, setToken } from '#lib/api/session.js';
import type { CashLine } from '$api/CashLine';
import OperationDialog from './OperationDialog.svelte';

const { postCash, cashBook, listDictionary } = vi.hoisted(() => ({
	postCash: vi.fn(),
	cashBook: vi.fn(),
	listDictionary: vi.fn(async () => [{ value: 'Доставка' }])
}));
vi.mock('#lib/api/cash.js', () => ({ postCash, cashBook }));
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary }));
vi.mock('#lib/app/context.svelte.js', () => {
	const points = [
		{ id: 1, name: 'Центр' },
		{ id: 2, name: 'Север' }
	];
	return { app: { activePoints: points, points } };
});
afterEach(() => {
	clearToken();
	postCash.mockReset();
	cashBook.mockReset();
	listDictionary.mockReset();
});

async function choose(field: string, value: string) {
	screen.getByRole('combobox', { name: new RegExp(field) }).focus();
	await userEvent.keyboard('{Enter}');
	await userEvent.click(await screen.findByText(value, { selector: '[role="option"]' }));
}
function openOperation(kind: 'expense' | 'opening' | 'transfer') {
	setToken('session-1', true, 1);
	const ondone = vi.fn(),
		onclose = vi.fn();
	render(
		OperationDialog,
		{ action: { kind, point: 1 }, today: '2026-12-10', ondone, onclose },
		{ wrapper: Tooltip.Provider }
	);
	return { ondone, onclose };
}

async function expense() {
	const { ondone, onclose } = openOperation('expense');
	await userEvent.type(screen.getByRole('textbox', { name: /Сумма/ }), '500');
	await choose('Статья', 'Доставка');
	const send = screen.getByRole('button', { name: 'Записать расход' });
	expect(send).toBeEnabled();
	return { send, ondone, onclose };
}

it.each(['до отправки', 'до ответа'])(
	'повторный вход того же сотрудника %s не мешает провести расход',
	async (stage) => {
		const { send, ondone, onclose } = await expense();
		const pending = Promise.withResolvers<void>();
		postCash.mockReturnValueOnce(pending.promise);
		const relogin = () =>
			localStorage.setItem('mw.session', JSON.stringify({ token: 'session-2', user_id: 1 }));
		if (stage === 'до отправки') relogin();
		await userEvent.click(send);
		expect(postCash).toHaveBeenCalledOnce();
		if (stage === 'до ответа') relogin();
		pending.resolve();
		await waitFor(() => expect(ondone).toHaveBeenCalledOnce());
		expect(onclose).not.toHaveBeenCalled();
	}
);

it('не отправляет расход после входа другого сотрудника и закрывает окно', async () => {
	const { send, ondone, onclose } = await expense();
	localStorage.setItem('mw.session', JSON.stringify({ token: 'session-2', user_id: 2 }));
	await userEvent.click(send);
	expect(postCash).not.toHaveBeenCalled();
	expect(ondone).not.toHaveBeenCalled();
	expect(onclose).toHaveBeenCalledOnce();
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

it('после отказа записи остатка окно читает его заново и отправляет новое значение', async () => {
	const result = (opening: number) => ({ by_method: [{ key: 'cash', totals: { opening } }] });
	cashBook.mockResolvedValueOnce(result(10000)).mockResolvedValueOnce(result(20000));
	postCash.mockRejectedValueOnce(new ApiError(422, 'validation', 'Остаток изменился', null));
	const { ondone } = openOperation('opening');
	await userEvent.type(screen.getByRole('textbox', { name: /Фактический остаток/ }), '500');
	const send = screen.getByRole('button', { name: 'Сохранить остаток' });
	await userEvent.click(send);
	expect(await screen.findByText('Остаток изменился')).toBeVisible();
	expect(ondone).not.toHaveBeenCalled();
	await waitFor(() => expect(cashBook).toHaveBeenCalledTimes(2));
	await waitFor(() => expect(send).toBeEnabled());
	await userEvent.click(send);
	expect(postCash.mock.calls.map(([command]) => command.operation.expected)).toEqual([
		10000, 20000
	]);
	await waitFor(() => expect(ondone).toHaveBeenCalledOnce());
});

it('не предлагает обнулить утренний остаток, когда аванс уже исключили в течение дня', async () => {
	cashBook.mockResolvedValue({
		by_method: [{ key: 'unknown', totals: { opening: 50000, adjustment: -50000, closing: 0 } }]
	});
	render(
		OperationDialog,
		{
			action: { kind: 'opening', point: 1, unspecified: true },
			today: '2026-12-10',
			ondone: vi.fn(),
			onclose: vi.fn(),
			onlegacy: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	const warning = await screen.findByText(/Остаток без способа оплаты/);
	expect(warning).not.toHaveTextContent(/укажите 0/);
	expect(warning).toHaveTextContent(/корректировк/);
});

it.each(['пустой справочник', 'ошибка чтения'])(
	'расход недоступен до повторной загрузки статей, если при открытии был %s',
	async (reason) => {
		const empty = reason === 'пустой справочник';
		if (empty) listDictionary.mockResolvedValueOnce([]);
		else listDictionary.mockRejectedValueOnce(new ApiError(503, 'network', 'Нет связи', null));
		openOperation('expense');
		await userEvent.type(screen.getByRole('textbox', { name: /Сумма/ }), '500');
		const send = screen.getByRole('button', { name: 'Записать расход' });
		const message = empty ? /Нет доступных статей/ : /Нет связи/;
		expect(await screen.findByText(message)).toBeVisible();
		expect(send).toBeDisabled();
		await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		expect(listDictionary).toHaveBeenCalledTimes(2);
		await choose('Статья', 'Доставка');
		expect(screen.queryByText(message)).toBeNull();
		expect(send).toBeEnabled();
		expect(postCash).not.toHaveBeenCalled();
	}
);

it('нельзя переместить деньги в ту же точку, скрытое значение «Куда» не восстанавливается', async () => {
	openOperation('transfer');
	await userEvent.type(screen.getByRole('textbox', { name: /Сумма/ }), '500');
	const send = screen.getByRole('button', { name: 'Переместить' });
	await choose('Куда', 'Север');
	expect(send).toBeEnabled();
	await choose('Откуда', 'Север');
	expect(send).toBeDisabled();
	await userEvent.click(send);
	expect(postCash).not.toHaveBeenCalled();
	await choose('Откуда', 'Центр');
	expect(screen.getByRole('combobox', { name: /Куда/ })).not.toHaveTextContent('Север');
});

it('возврат сверх доступного называет предел', async () => {
	const source: CashLine = {
		id: 1,
		kind: 'payment',
		day: '2026-12-10',
		payment_time: null,
		created_at: '2026-12-10T12:15:00',
		point_id: 0,
		point: 'Без точки',
		target_point_id: null,
		target_point: null,
		method: 'cash',
		amount: 150000,
		category: '',
		contact: '',
		note: '',
		employee: '',
		received_by: '',
		order_id: 3,
		related_id: null,
		estimated: false,
		expected: null,
		counted: null,
		can_reverse: false,
		warranty_order_id: null,
		refundable: 100000
	};
	render(
		OperationDialog,
		{
			action: { kind: 'refund', point: 0, source },
			today: source.day,
			ondone: vi.fn(),
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	const field = screen.getByRole('textbox', { name: /Сумма/ });
	await userEvent.clear(field);
	await userEvent.type(field, '1500');
	await userEvent.tab();
	expect(field).toHaveAttribute('aria-invalid', 'true');
	expect(screen.getByText('Введите сумму до 1 000 ₽')).toBeVisible();
});
