import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import PaymentDialog from './PaymentDialog.svelte';

const me = vi.hoisted(() => ({ open_mode: false, name: 'Тестовый' }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		me,
		cashSupported: true,
		activePoints: [{ id: 7, name: 'Центр' }],
		points: [{ id: 7, name: 'Центр' }]
	}
}));
beforeEach(() => {
	me.open_mode = false;
	serverClock.sync('2026-11-26T23:15:00');
});

afterEach(() => {
	for (const item of [...toast.items]) toast.dismiss(item.id);
});

function show(onaccept = vi.fn().mockResolvedValue(undefined), balance: number | null = 150_000) {
	render(PaymentDialog, { open: true, order: order(7), masters: [], balance, onaccept });
	return onaccept;
}

it('передаёт точку отдельного платежа', async () => {
	const post = show();
	Element.prototype.scrollIntoView ??= () => {};
	screen.getByRole('combobox', { name: 'Точка оплаты' }).focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	await userEvent.click(options.find((o) => o.textContent?.trim() === 'Центр')!);
	await userEvent.click(screen.getByRole('button', { name: /^Принять/ }));
	expect(post).toHaveBeenCalledWith(expect.objectContaining({ payment_point_id: 7 }));
});

it('starts with today, the remaining and the signed-in name', () => {
	show();
	expect(screen.getByRole('dialog', { name: 'Оплата по заказу № 7' })).toBeInTheDocument();
	expect(screen.getByRole('radio', { name: 'Наличные' })).toBeChecked();
	expect(screen.getByRole('textbox', { name: /День/ })).toHaveValue('26.11.2026');
	expect(
		(screen.getByRole('textbox', { name: /Сумма/ }) as HTMLInputElement).value.replace(/\s/g, '')
	).toBe('1500');
	expect(screen.getByRole('combobox', { name: 'Кто принял' })).toHaveValue('Тестовый');
});

it('open mode starts with an empty «Кто принял»', () => {
	me.open_mode = true;
	show();
	expect(screen.getByRole('combobox', { name: 'Кто принял' })).toHaveValue('');
});

it.each([null, 0, -100])('empty initial amount with a remaining balance of %s', (balance) => {
	show(undefined, balance);
	expect(screen.getByRole('textbox', { name: /Сумма/ })).toHaveValue('');
});

it.each(['27.11.2026', '14.11.2026'])(
	'a day outside the order range (%s) is not sent',
	async (day) => {
		const onaccept = show();
		const field = screen.getByRole('textbox', { name: /День/ });
		await userEvent.clear(field);
		await userEvent.type(field, day);
		await userEvent.click(screen.getByRole('button', { name: /^Принять/ }));
		expect(onaccept).not.toHaveBeenCalled();
		expect(field).toHaveAttribute('aria-invalid', 'true');
	}
);

it.each([
	['day', 'payment_day', 'День'],
	['amount', 'out_of_range', 'Сумма'],
	['received_by', 'too_long', 'Кто принял']
])('the server error for %s is shown under its field', async (field, code, label) => {
	const message = 'Проверьте значение';
	const reason = new ApiError(422, 'validation', message, {
		code: 'validation',
		message,
		fields: [{ field: field!, code: code!, message: 'Ошибка поля' }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});
	show(vi.fn().mockRejectedValue(reason));
	await userEvent.click(screen.getByRole('button', { name: /^Принять/ }));
	expect(await screen.findByText('Ошибка поля')).toBeInTheDocument();
	expect(
		screen.getByRole(field === 'received_by' ? 'combobox' : 'textbox', { name: new RegExp(label!) })
	).toHaveAccessibleDescription('Ошибка поля');
});

it('Ctrl+Enter takes the payment', async () => {
	const onaccept = show();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	await waitFor(() =>
		expect(onaccept).toHaveBeenCalledWith({
			day: '2026-11-26',
			payment_method: 'cash',
			payment_time: '23:15:00',
			amount: 150_000,
			received_by: 'Тестовый'
		})
	);
});

it('передаёт часы и минуты поступления и выбранный способ оплаты', async () => {
	const onaccept = show();
	const input = screen.getByLabelText('Время оплаты');
	expect(input).toHaveValue('23:15');
	await userEvent.clear(input);
	await userEvent.type(input, '12:37');
	await userEvent.click(screen.getByRole('radio', { name: 'Перевод' }));
	await userEvent.click(screen.getByRole('button', { name: /^Принять/ }));
	expect(onaccept).toHaveBeenCalledWith(
		expect.objectContaining({ payment_time: '12:37:00', payment_method: 'transfer' })
	);
});

it.each(['online', 'shortcut'])(
	'после обрыва сверки повторяет только проверку при %s',
	async (trigger) => {
		const onaccept = vi.fn().mockRejectedValue(new ApiError(0, 'network', 'Нет связи', null));
		const onverify = vi.fn().mockResolvedValue(null);
		render(PaymentDialog, {
			open: true,
			order: order(7),
			masters: [],
			balance: 150_000,
			onaccept,
			onverify
		});
		await userEvent.click(screen.getByRole('button', { name: /^Принять/ }));
		expect(await screen.findByRole('button', { name: /Проверить платёж/ })).toBeVisible();
		expect(screen.getByRole('textbox', { name: /Сумма/ })).toBeDisabled();
		if (trigger === 'online') window.dispatchEvent(new Event('online'));
		else await userEvent.keyboard('{Control>}{Enter}{/Control}');
		await waitFor(() => expect(onverify).toHaveBeenCalledOnce());
		expect(onaccept).toHaveBeenCalledOnce();
	}
);

it('устаревшую оплату перечитывает без автоматической записи и просит снова открыть форму', async () => {
	const onaccept = vi.fn().mockRejectedValue(
		new ApiError(422, 'validation', 'Проверьте платёж', {
			code: 'validation',
			message: 'Проверьте платёж',
			fields: [{ field: 'payment', code: 'paid_changed', message: 'Сумма изменилась' }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		})
	);
	const onverify = vi.fn().mockResolvedValue(null);
	render(PaymentDialog, {
		open: true,
		order: order(7),
		masters: [],
		balance: 50_000,
		paid: 30_000,
		decisionId: 3,
		onaccept,
		onverify
	});
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	await waitFor(() => expect(onverify).toHaveBeenCalledOnce());
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	expect(toast.items.at(-1)).toMatchObject({
		tone: 'danger',
		message: 'Расчёт изменился. Проверьте обновлённые суммы и подтвердите заново.'
	});
	expect(onaccept).toHaveBeenCalledWith(
		expect.objectContaining({ expected_paid: 30_000, expected_decision: 3 })
	);
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(onaccept).toHaveBeenCalledOnce();
});

it('при смене версии не подтверждает прежнюю сумму за нового клиента', async () => {
	const onaccept = vi.fn().mockRejectedValue(new ApiError(409, 'conflict', 'Заказ изменён', null));
	const onverify = vi.fn().mockResolvedValue(null);
	const { rerender } = render(PaymentDialog, {
		open: true,
		order: order(7, { version: 12 }),
		paid: 10_000,
		decisionId: null,
		balance: 50_000,
		masters: [],
		onaccept,
		onverify
	});
	await rerender({ order: order(7, { version: 13, client_id: 93 }), paid: 20_000 });
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(onaccept).toHaveBeenCalledWith(
		expect.objectContaining({
			expected_version: 12,
			expected_paid: 10_000,
			expected_decision: null
		})
	);
	await waitFor(() => expect(onverify).toHaveBeenCalledOnce());
});
