import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import type { CashLine } from '$api/CashLine';
import OperationDialog from './OperationDialog.svelte';

const postCash = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/cash.js', () => ({ postCash }));
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary: async () => [{ value: 'Доставка' }] }));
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
});

async function choose(field: string, value: string) {
	screen.getByRole('combobox', { name: new RegExp(field) }).focus();
	await userEvent.keyboard('{Enter}');
	await userEvent.click(await screen.findByText(value, { selector: '[role="option"]' }));
}
async function expense() {
	setToken('session-1', true, 1);
	const ondone = vi.fn(),
		onclose = vi.fn();
	render(
		OperationDialog,
		{ action: { kind: 'expense', point: 1 }, today: '2026-12-10', ondone, onclose },
		{ wrapper: Tooltip.Provider }
	);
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

it('смена исходной точки на точку назначения очищает Куда без восстановления скрытого значения', async () => {
	render(
		OperationDialog,
		{
			action: { kind: 'transfer', point: 1 },
			today: '2026-12-10',
			ondone: vi.fn(),
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	await choose('Куда', 'Север');
	await choose('Откуда', 'Север');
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
