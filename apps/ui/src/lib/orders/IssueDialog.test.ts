import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeAll, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { printSettings } from '#lib/print/settings.svelte.js';
import IssueDialog from './IssueDialogHarness.test-helper.svelte';

const can = vi.hoisted(() => vi.fn<(permission: string) => boolean>(() => true));
const me = vi.hoisted(() => ({ user_id: 3, open_mode: false, name: 'Тестова Анна Александровна' }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can,
		me,
		settings: { issue_required: [], client_part_warranty: 'Срок указан для работ по установке.' }
	}
}));

vi.mock('#lib/print/platform.js', () => ({ canPrintDirectly: () => true }));

it('число копий действует только для текущей выдачи', async () => {
	const { ui, onissue } = show();
	const copies = screen.getByRole('textbox', { name: 'Копий акта' });
	expect(copies).toHaveValue('1');
	await ui.clear(copies);
	await ui.type(copies, '3');
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(expect.objectContaining({ printAct: true, copies: 3 }));
	expect(printSettings.actCopies).toBe(1);
});

function show(
	paid: number | null = 50_000,
	price: number | null = 350_000,
	values: Parameters<typeof order>[1] = {}
) {
	const onissue = vi.fn(async () => {});
	const props = {
		open: true,
		order: order(7, { prepayment: 10_000, final_price: price, ...values }),
		paid,
		dictionaries: { masters: [], warranty: [] },
		defaultWarranty: '',
		onretry: vi.fn(async () => {}),
		onissue
	};
	return { ...render(IssueDialog, props), onissue, props, ui: userEvent.setup() };
}

const take = () => screen.queryByRole('switch', { name: 'Принять оплату' });
const amount = () => screen.getByRole('textbox', { name: 'Сумма оплаты' });
const debt = () => screen.getByRole('radio', { name: /Оставить в долг/ });
const submit = () => screen.getByRole('button', { name: 'Выдать и напечатать' });
const withoutPrint = () => screen.getByRole('button', { name: 'Выдать без печати' });

it('показывает условия сервиса отдельно от срока и не дописывает их при выдаче', async () => {
	const { ui, onissue } = show(undefined, undefined, {
		client_part_info: { name: 'Дисплей', pending: false },
		client_part: 'Дисплей',
		warranty: '30 дней'
	});
	expect(screen.getByText(/Срок указан для работ по установке/)).toBeVisible();
	expect(screen.getByRole('dialog')).toHaveTextContent('Дисплей');
	expect(screen.getByRole('combobox', { name: 'Гарантия на работы' })).toHaveValue('30 дней');
	await ui.click(withoutPrint());
	expect(onissue).toHaveBeenCalledWith(expect.objectContaining({ warranty: '30 дней' }));
});

it('показывает причину отклонения решения сервером и не повторяет выдачу без выбора', async () => {
	const { ui, onissue } = show();
	const message = 'Сервер не поддерживает выбор расчёта. Обновите сервер.';
	onissue.mockRejectedValueOnce(
		new ApiError(422, 'validation', 'Проверьте введённые данные', {
			code: 'validation',
			message: 'Проверьте введённые данные',
			fields: [{ field: 'settlement', code: 'invalid', message }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		})
	);
	await ui.click(take()!);
	await ui.click(debt());
	await ui.click(withoutPrint());
	expect(await screen.findByText(message)).toBeVisible();
	expect(onissue).toHaveBeenCalledExactlyOnceWith(
		expect.objectContaining({ settlement: { kind: 'collectible' } })
	);
	expect(debt()).toBeChecked();
});

it('указывает вошедшего сотрудника рядом с обеими командами выдачи', () => {
	show();
	const signature = screen.getByText('Выдаёт Тестова Анна Александровна');
	expect(signature.parentElement).toContainElement(submit());
	expect(signature.parentElement).toContainElement(withoutPrint());
});

it('в открытом режиме не ставит персональную подпись', () => {
	me.open_mode = true;
	try {
		show();
		expect(screen.queryByText(/Выдаёт/)).toBeNull();
	} finally {
		me.open_mode = false;
	}
});

it('после выдачи коллегой оставляет несохранённый текст и цену для копирования без повторной выдачи', async () => {
	const { ui, onissue, props, rerender } = show();
	await ui.type(
		screen.getByRole('textbox', { name: 'Выполненные работы' }),
		'Чистка{Enter}Замена разъёма'
	);
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	await ui.clear(price);
	await ui.type(price, '4200');
	onissue.mockImplementationOnce(async () => {
		await rerender({
			...props,
			order: { ...props.order, version: 2, work_done: 'Заменили дисплей', status_id: 4 },
			issuedNotice: 'Заказ № 7 уже выдан. Новый платёж не добавлен.'
		});
		throw new ApiError(409, 'conflict', 'Заказ изменили', null);
	});
	await ui.click(submit());
	expect(await screen.findByText(/уже выдан/)).toBeInTheDocument();
	expect(screen.getByText('Ваш вариант не сохранён')).toBeInTheDocument();
	expect(screen.getByText(/Чистка Замена разъёма/).textContent).toBe('Чистка\nЗамена разъёма');
	expect(screen.getByText('4 200 ₽')).toBeInTheDocument();
	expect(screen.queryByRole('textbox')).toBeNull();
	expect(screen.queryByRole('button', { name: /^Выдать/ })).toBeNull();
	await ui.keyboard('{Control>}{Enter}{/Control}{Meta>}{Enter}{/Meta}');
	expect(onissue).toHaveBeenCalledTimes(1);
	await ui.click(screen.getByText('Закрыть'));
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

it('после конфликта показывает новые работы, цену и остаток до повторного подтверждения', async () => {
	const { ui, onissue, props, rerender } = show();
	const work = screen.getByRole('textbox', { name: 'Выполненные работы' });
	await ui.type(work, 'Чистка');
	await ui.clear(amount());
	await ui.type(amount(), '700');
	await ui.click(debt());
	onissue.mockImplementationOnce(async () => {
		await rerender({
			...props,
			order: { ...props.order, version: 2, work_done: 'Замена экрана', final_price: 400_000 }
		});
		throw new ApiError(409, 'conflict', 'Заказ изменили', null);
	});
	await ui.click(submit());
	expect(await screen.findByText(/Проверьте обновлённые данные/)).toBeInTheDocument();
	expect(onissue).toHaveBeenCalledTimes(1);
	expect(props.onretry).toHaveBeenCalledOnce();
	expect(work).toHaveValue('Замена экрана');
	expect(screen.getByText('Ваш вариант не сохранён')).toBeInTheDocument();
	expect(screen.getByText('Чистка')).toBeInTheDocument();
	expect(amount()).toHaveDisplayValue(/3\s500/);
	await ui.click(submit());
	expect(onissue).toHaveBeenLastCalledWith(
		expect.objectContaining({
			work_done: 'Замена экрана',
			final_price: 400_000,
			payment: 350_000
		})
	);
});

it('после изменения комментария коллегой сохраняет свой текст и цену, но пересчитывает оплату', async () => {
	const { ui, onissue, props, rerender } = show();
	const work = screen.getByRole('textbox', { name: 'Выполненные работы' });
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	await ui.type(work, 'Чистка{Enter}Замена разъёма');
	await ui.clear(price);
	await ui.type(price, '4000');
	await ui.clear(amount());
	await ui.type(amount(), '700');
	await ui.click(debt());
	onissue.mockImplementationOnce(async () => {
		await rerender({
			...props,
			paid: 100_000,
			order: { ...props.order, version: 2, internal_comment: 'Уточнили время выдачи' }
		});
		throw new ApiError(409, 'conflict', 'Заказ изменили', null);
	});
	await ui.click(submit());
	expect(await screen.findByText(/Проверьте обновлённые данные/)).toBeInTheDocument();
	expect(work).toHaveValue('Чистка\nЗамена разъёма');
	expect(price).toHaveDisplayValue(/4\s000/);
	expect(screen.queryByText('Ваш вариант не сохранён')).not.toBeInTheDocument();
	expect(amount()).toHaveDisplayValue(/3\s000/);
	await ui.click(submit());
	expect(onissue).toHaveBeenLastCalledWith(
		expect.objectContaining({
			work_done: 'Чистка\nЗамена разъёма',
			final_price: 400_000,
			payment: 300_000
		})
	);
});

it('при спорной цене сохраняет отдельно свою сумму, в расчёте участвует новая цена и своя скидка', async () => {
	const { ui, onissue, props, rerender } = show();
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	await ui.clear(price);
	await ui.type(price, '4800');
	await ui.type(screen.getByRole('textbox', { name: 'Скидка' }), '200');
	onissue.mockImplementationOnce(async () => {
		await rerender({
			...props,
			order: { ...props.order, version: 2, final_price: 400_000 }
		});
		throw new ApiError(409, 'conflict', 'Заказ изменили', null);
	});
	await ui.click(submit());
	expect(await screen.findByText('Ваш вариант не сохранён')).toBeInTheDocument();
	expect(screen.getByText('4 800 ₽')).toBeInTheDocument();
	expect(price).toHaveDisplayValue(/4\s000/);
	expect(amount()).toHaveDisplayValue(/3\s300/);
});

it('offers to take the rest, showing all payments in the calculation', () => {
	show();
	expect(screen.getByText('К оплате 3 000 ₽')).toBeInTheDocument();
	expect(screen.getByText(/Итого за заказ 3 500 ₽ − оплачено 500 ₽/)).toBeInTheDocument();
	expect(take()).toBeChecked();
	expect(amount()).toHaveDisplayValue(/3\s000/);
});

it('после снижения цены показывает переплату вместо отрицательной суммы к оплате', async () => {
	const { ui } = show(150_000, 200_000);
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	await ui.clear(price);
	await ui.type(price, '1000');
	expect(screen.getByText('Переплата 500 ₽')).toBeInTheDocument();
	expect(take()).toBeNull();
});

it.each([
	[350_000, 350_000],
	[400_000, 350_000],
	[0, null]
])('skips the payment when paid=%s and final price=%s', async (paid, price) => {
	const { ui, onissue } = show(paid, price);
	expect(take()).toBeNull();
	expect(screen.queryByRole('textbox', { name: 'Сумма оплаты' })).toBeNull();
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(expect.objectContaining({ payment: null }));
});

it('при частичной оплате требует решение для точного остатка на обеих кнопках и с клавиатуры', async () => {
	const { ui, onissue } = show();
	await ui.clear(amount());
	await ui.type(amount(), '1000');
	expect(submit()).toBeDisabled();
	expect(withoutPrint()).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}{Meta>}{Enter}{/Meta}');
	expect(onissue).not.toHaveBeenCalled();
	expect(debt()).toHaveAccessibleName(/Оставить в долг 2\s000\s₽/);
	await ui.click(debt());
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({ payment: 100_000, settlement: { kind: 'collectible' } })
	);
});

it('updates the suggested amount after entering the price and discount', async () => {
	const { ui } = show(50_000, null);
	await ui.type(screen.getByRole('textbox', { name: 'Базовая цена' }), '3500');
	await ui.type(screen.getByRole('textbox', { name: 'Скидка' }), '200');
	expect(amount()).toHaveDisplayValue(/2\s800/);
});

it('switching off disables the amount and sends no payment', async () => {
	const { ui, onissue } = show();
	await ui.click(take()!);
	expect(amount()).toBeDisabled();
	expect(submit()).toBeDisabled();
	await ui.click(debt());
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(expect.objectContaining({ payment: null }));
});

it('refuses a zero payment', async () => {
	const { ui, onissue } = show();
	await ui.clear(amount());
	await ui.type(amount(), '0');
	await ui.click(submit());
	expect(onissue).not.toHaveBeenCalled();
	expect(screen.getByText('Сумма оплаты — больше нуля')).toBeInTheDocument();
});

it('waits for the payment total and lets the operator retry a failed read', async () => {
	const { ui, props, rerender, onissue } = show(null);
	expect(take()).toBeNull();
	expect(submit()).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onissue).not.toHaveBeenCalled();
	const onretry = vi.fn();
	await rerender({ ...props, paymentError: 'Нет связи', onretry });
	await ui.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(onretry).toHaveBeenCalledOnce();
	await rerender({ ...props, paid: 100_000, paymentError: null });
	expect(amount()).toHaveDisplayValue(/2\s500/);
	expect(submit()).toBeEnabled();
});

it.each([200_000, 350_000])(
	'requires confirmation of a new balance after another workplace pays (paid=%i)',
	async (paid) => {
		const { ui, props, rerender, onissue } = show();
		const read = Promise.withResolvers<void>();
		const onretry = vi.fn(() => read.promise);
		const message = 'Сумма уже внесённых платежей изменилась. Проверьте остаток перед выдачей';
		const error = new ApiError(422, 'validation', 'Проверьте введённые данные', {
			code: 'validation',
			message: '',
			fields: [{ field: 'payment', code: 'paid_changed', message }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});
		onissue.mockRejectedValueOnce(error);
		await rerender({ ...props, onretry });
		await ui.clear(amount());
		await ui.type(amount(), '700');
		await ui.click(debt());
		await ui.click(submit());
		expect(onretry).toHaveBeenCalledOnce();
		expect(await screen.findByText(message)).toBeInTheDocument();
		await ui.keyboard('{Control>}{Enter}{/Control}');
		expect(onissue).toHaveBeenCalledTimes(1);
		await rerender({ ...props, paid, onretry });
		read.resolve();
		await waitFor(() => expect(submit()).toBeEnabled());
		if (paid === 350_000) {
			expect(take()).toBeNull();
		} else {
			expect(amount()).toHaveDisplayValue(/1\s500/);
		}
		expect(screen.getByText(message)).toBeInTheDocument();
		await ui.click(submit());
		expect(onissue).toHaveBeenLastCalledWith(
			expect.objectContaining({ payment: paid === 350_000 ? null : 150_000 })
		);
	}
);

it('выдаёт без печати и без передачи числа копий, платёж сохраняет', async () => {
	const { ui, onissue } = show();
	const before = localStorage.getItem('mw.print');
	expect(screen.queryByRole('switch', { name: 'Без печати только сейчас' })).toBeNull();
	expect(screen.queryByRole('switch', { name: 'Печатать акт выдачи' })).toBeNull();
	expect(take()).toBeChecked();
	expect(submit().textContent?.trim()).toBe('Выдать и напечатать');
	expect(screen.queryByRole('tooltip')).toBeNull();
	await ui.click(withoutPrint());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({ printAct: false, payment: 300000 })
	);
	expect(onissue.mock.calls[0]).toEqual([
		expect.not.objectContaining({ copies: expect.anything() })
	]);
	expect(localStorage.getItem('mw.print')).toBe(before);
});

it('обе кнопки ждут загрузки оплаты и блокируют повторную выдачу', async () => {
	const { ui, onissue, props, rerender } = show(null);
	expect(submit()).toBeDisabled();
	expect(withoutPrint()).toBeDisabled();
	await rerender({ ...props, paid: 50000 });
	const pending = Promise.withResolvers<void>();
	onissue.mockReturnValueOnce(pending.promise);
	const secondary = withoutPrint();
	const primary = submit();
	await ui.click(secondary);
	expect(secondary).toHaveAttribute('aria-busy', 'true');
	expect(primary).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onissue).toHaveBeenCalledOnce();
	pending.resolve();
	await waitFor(() => expect(primary).toBeEnabled());
});

it('скидку и срочность считает от одной цены и пересчитывает при её правке', async () => {
	const { ui, onissue } = show();
	for (const [name, value] of [
		['Скидка', '12,5'],
		['За срочность', '20']
	] as const) {
		await ui.click(screen.getByRole('button', { name: name + ' в процентах' }));
		const field = screen.getByRole('textbox', { name });
		await ui.clear(field);
		await ui.type(field, value);
	}
	expect(amount()).toHaveDisplayValue(/3\s262,50/);
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	await ui.clear(price);
	await ui.type(price, '1000,04');
	expect(amount()).toHaveDisplayValue('575,04');
	expect(screen.getByText('Итого за заказ 1 075,04 ₽ − оплачено 500 ₽')).toBeInTheDocument();
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({
			payment: 57504,
			discount_rule: { percent_bps: 1250 },
			urgency_rule: { percent_bps: 2000 }
		})
	);
});

it('переводит наценку в проценты от текущей цены и обратно в фиксированную сумму', async () => {
	const { ui, onissue } = show(0, 600_000);
	const fee = () => screen.getByRole('textbox', { name: 'За срочность' });
	await ui.clear(fee());
	await ui.type(fee(), '750');
	await ui.click(screen.getByRole('button', { name: 'За срочность в процентах' }));
	expect(fee()).toHaveValue('12,50');
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	await ui.clear(price);
	await ui.type(price, '4000');
	await ui.click(screen.getByRole('button', { name: 'За срочность суммой' }));
	expect(fee()).toHaveValue('500');
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({ urgency_rule: { amount: 50_000 }, payment: 450_000 })
	);
});

it('пересчитывает стоимость при переключении скидки на проценты', async () => {
	const { ui } = show(0, 600_000);
	const discount = () => screen.getByRole('textbox', { name: 'Скидка' });
	await ui.clear(discount());
	await ui.type(discount(), '100');
	expect(discount()).not.toHaveAccessibleDescription(/1,67\s%/);
	expect(screen.getByText('К оплате 5 900 ₽')).toBeInTheDocument();
	expect(amount()).toHaveDisplayValue(/5\s900/);
	await ui.click(screen.getByRole('button', { name: 'Скидка в процентах' }));
	expect(discount()).toHaveValue('1,67');
	expect(screen.getByText('К оплате 5 899,80 ₽')).toBeInTheDocument();
	expect(discount()).toHaveAccessibleDescription(/^100,20\s₽$/);
	expect(amount()).toHaveDisplayValue(/5\s899,80/);
});

it.each([null, 0])('при цене %s сохраняет ненулевую скидку в исходных единицах', async (price) => {
	const { ui } = show(0, price);
	const discount = () => screen.getByRole('textbox', { name: 'Скидка' });
	const percent = () => screen.getByRole('button', { name: 'Скидка в процентах' });
	await ui.clear(discount());
	await ui.type(discount(), '600');
	expect(percent()).toBeDisabled();
	await ui.clear(discount());
	await ui.click(percent());
	await ui.type(discount(), '10');
	expect(screen.getByRole('button', { name: 'Скидка суммой' })).toBeDisabled();
	expect(discount()).toHaveValue('10');
});

it('не пересчитывает скидку по части ошибочно введённой цены или скидки', async () => {
	const { ui } = show(0, 600_000);
	const price = screen.getByRole('textbox', { name: 'Базовая цена' });
	const discount = screen.getByRole('textbox', { name: 'Скидка' });
	const percent = screen.getByRole('button', { name: 'Скидка в процентах' });
	await ui.clear(discount);
	await ui.type(discount, '600');
	await ui.clear(price);
	await ui.type(price, '4000x');
	expect(percent).toBeDisabled();
	await ui.clear(price);
	await ui.type(price, '4000');
	expect(percent).toBeEnabled();
	await ui.clear(discount);
	await ui.type(discount, '100x');
	expect(percent).toBeDisabled();
});

it('при выдаче передаёт способ и время платежа', async () => {
	const { ui, onissue } = show();
	await ui.click(screen.getByRole('radio', { name: 'Карта' }));
	const time = screen.getByLabelText('Время оплаты');
	await ui.clear(time);
	await ui.type(time, '09:35');
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({ payment: 300000, payment_method: 'card', payment_time: '09:35:00' })
	);
});

it('без права на кассу можно подтвердить долг, но нельзя уступить остаток или выкупить аппарат', async () => {
	can.mockImplementation((p) => p !== 'cash');
	try {
		const { ui, onissue } = show();
		expect(take()).toBeNull();
		expect(submit()).toBeDisabled();
		expect(screen.queryByRole('radio', { name: 'Клиент ничего не должен' })).toBeNull();
		screen.getByRole('combobox', { name: /Результат/ }).focus();
		await ui.keyboard('{Enter}');
		expect(
			(await screen.findAllByRole('option', { hidden: true })).map((o) => o.textContent?.trim())
		).not.toContain('Выкуп сервисом');
		await ui.keyboard('{Escape}');
		await ui.click(debt());
		await ui.click(submit());
		expect(onissue).toHaveBeenCalledWith(
			expect.objectContaining({ payment: null, settlement: { kind: 'collectible' } })
		);
	} finally {
		can.mockReset();
	}
});

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

async function outcome(ui: ReturnType<typeof userEvent.setup>, name: string, field = 'Результат') {
	screen.getByRole('combobox', { name: new RegExp(field) }).focus();
	await ui.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	await ui.click(options.find((o) => o.textContent?.trim() === name)!);
}

const masters = [
	{ id: 3, display_name: me.name, active: true },
	{ id: 5, display_name: 'Иван', active: true }
];

it('при выдаче без права назначения мастер может указать только себя', async () => {
	can.mockImplementation((p) => p !== 'order_master_assign');
	try {
		const { ui, onissue, props, rerender } = show();
		await rerender({ ...props, dictionaries: { masters, warranty: [] } });
		screen.getByRole('combobox', { name: /Мастер/ }).focus();
		await ui.keyboard('{Enter}');
		const options = await screen.findAllByRole('option', { hidden: true });
		expect(options.map((o) => o.textContent?.trim())).toEqual(['Не выбран', me.name]);
		await ui.click(options[1]!);
		await ui.click(withoutPrint());
		expect(onissue).toHaveBeenCalledWith(expect.objectContaining({ master_user_id: 3 }));
	} finally {
		can.mockReset();
	}
});

it('при выдаче без ремонта нельзя снять мастера или заменить его собой', async () => {
	can.mockImplementation((p) => p !== 'order_master_assign');
	try {
		const { ui, onissue, props, rerender } = show();
		await rerender({ ...props, open: false });
		await rerender({
			...props,
			order: { ...props.order, master_user_id: 5, master: 'Иван' },
			dictionaries: { masters, warranty: [] }
		});
		await outcome(ui, 'Только диагностика');
		const master = screen.getByRole('combobox', { name: /Мастер/ });
		expect(master).toHaveTextContent('Иван');
		expect(master).toBeDisabled();
		await ui.type(screen.getByRole('textbox', { name: /Заключение/ }), 'Требуется новый шлейф');
		await ui.click(withoutPrint());
		expect(onissue).toHaveBeenCalledWith(
			expect.objectContaining({
				without_repair: expect.objectContaining({ master_user_id: 5 })
			})
		);
	} finally {
		can.mockReset();
	}
});

it('объясняет, кто может заполнить недоступное обязательное поле мастера', async () => {
	can.mockImplementation((p) => p !== 'order_master_assign');
	try {
		const { ui, props, rerender } = show();
		await rerender({ ...props, dictionaries: { masters: masters.slice(1), warranty: [] } });
		await outcome(ui, 'Только диагностика');
		const master = screen.getByRole('combobox', { name: /Мастер/ });
		expect(master).toBeDisabled();
		expect(master).toHaveAccessibleDescription(/правом «Назначение мастера»/);
	} finally {
		can.mockReset();
	}
});

it('бесплатный отказ учитывает переплату, требует пояснение и не предлагает принять деньги', async () => {
	const { ui, onissue } = show();
	await outcome(ui, 'Отказ клиента');
	expect(screen.getByText('К возврату 500 ₽')).toBeInTheDocument();
	expect(screen.getByText(/без гарантии/i)).toBeInTheDocument();
	expect(take()).toBeNull();
	expect(screen.queryByRole('textbox', { name: 'Скидка' })).toBeNull();
	await ui.click(withoutPrint());
	const reason = screen.getByRole('textbox', { name: /Причина отказа/ });
	expect(reason).toHaveFocus();
	expect(onissue).not.toHaveBeenCalled();
	await ui.type(reason, '  Не устроила цена  ');
	await ui.click(withoutPrint());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({
			without_repair: {
				outcome: 'declined',
				reason: 'Не устроила цена',
				diagnostic_price: 0,
				master_user_id: null
			},
			payment: null,
			printAct: false
		})
	);
});

it('диагностика хранит отдельный черновик, требует мастера и ограничивает доплату', async () => {
	const { ui, onissue, props, rerender } = show();
	await rerender({
		...props,
		dictionaries: { masters: [{ id: 5, display_name: 'Иван', active: true }], warranty: [] }
	});
	const works = () => screen.getByRole('textbox', { name: 'Выполненные работы' });
	await ui.type(works(), 'Замена дисплея');
	await outcome(ui, 'Только диагностика');
	await ui.type(screen.getByRole('textbox', { name: /Заключение/ }), 'Требуется новый шлейф');
	const price = screen.getByRole('textbox', { name: /Стоимость диагностики/ });
	await ui.clear(price);
	await ui.type(price, '800');
	expect(amount()).toHaveDisplayValue('300');
	await ui.click(submit());
	const master = screen.getByRole('combobox', { name: /Мастер/ });
	expect(master).toHaveFocus();
	await outcome(ui, 'Иван', 'Мастер');
	await ui.clear(amount());
	await ui.type(amount(), '301');
	await ui.click(submit());
	expect(onissue).not.toHaveBeenCalled();
	await outcome(ui, 'Ремонт выполнен');
	expect(works()).toHaveValue('Замена дисплея');
	expect(amount()).toHaveDisplayValue(/3\s000/);
	await outcome(ui, 'Только диагностика');
	expect(screen.getByRole('textbox', { name: /Заключение/ })).toHaveValue('Требуется новый шлейф');
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({
			without_repair: {
				outcome: 'diagnostics',
				reason: 'Требуется новый шлейф',
				diagnostic_price: 80000,
				master_user_id: 5
			},
			payment: 30000,
			printAct: true
		})
	);
});

it('при повторной выдаче предупреждает о старой отметке до изменения работ или выбора результата', async () => {
	const { ui, onissue, props, rerender } = show();
	const work_done = 'Без ремонта\nТолько диагностика. Требуется шлейф';
	await rerender({ ...props, open: false });
	await rerender({
		...props,
		order: { ...props.order, work_done, issued_at: '2026-11-25T10:00:00' }
	});
	const field = screen.getByRole('textbox', { name: 'Выполненные работы' });
	expect(field).toHaveValue(work_done);
	await ui.click(submit());
	expect(onissue).not.toHaveBeenCalled();
	expect(screen.getByText(/Осталась отметка «Без ремонта»/)).toBeInTheDocument();
	await ui.clear(field);
	await ui.type(field, 'Установлен шлейф');
	await ui.click(submit());
	expect(onissue).toHaveBeenCalledWith(expect.objectContaining({ work_done: 'Установлен шлейф' }));
});

it('после изменения оплаты, цены, скидки или поступления сбрасывает выбор, при полном расчёте скрывает его', async () => {
	const { ui, props, rerender } = show();
	await ui.clear(amount());
	await ui.type(amount(), '500');
	for (const name of ['Сумма оплаты', 'Базовая цена', 'Скидка']) {
		await ui.click(debt());
		expect(submit()).toBeEnabled();
		const field = screen.getByRole('textbox', { name });
		await ui.clear(field);
		await ui.type(field, name === 'Сумма оплаты' ? '100' : name === 'Скидка' ? '50' : '2000');
		expect(debt()).not.toBeChecked();
		expect(submit()).toBeDisabled();
	}
	await ui.click(debt());
	await rerender({ ...props, paid: 60_000 });
	expect(debt()).not.toBeChecked();
	await rerender({ ...props, paid: 185_000 });
	expect(screen.queryByRole('radio', { name: /Оставить в долг/ })).toBeNull();
	expect(submit()).toBeEnabled();
});

it('показывает уступку и новую выручку, для другого основания требует пояснение', async () => {
	const { ui, onissue } = show();
	await ui.clear(amount());
	await ui.type(amount(), '1000');
	await ui.click(screen.getByRole('radio', { name: 'Клиент ничего не должен' }));
	expect(screen.getByText(/Уступка 2 000 ₽.*выручка 1 500 ₽/i)).toBeInTheDocument();
	expect(submit()).toBeDisabled();
	await outcome(ui, 'Другое', 'Основание');
	const note = screen.getByRole('textbox', { name: /Пояснение/ });
	await ui.type(note, '  ');
	expect(withoutPrint()).toBeDisabled();
	await ui.type(note, ' Согласовали с директором ');
	await ui.click(withoutPrint());
	expect(onissue).toHaveBeenCalledWith(
		expect.objectContaining({
			final_price: 350_000,
			payment: 100_000,
			settlement: { kind: 'waived', reason: 'Другое. Согласовали с директором' }
		})
	);
});

it('при выкупе нужна закрытая диагностика, сумма и пояснение, акт не печатается', async () => {
	const { ui, props, rerender, onissue } = show();
	await rerender({ ...props, dictionaries: { masters, warranty: [] } });
	await outcome(ui, 'Выкуп сервисом');
	const confirm = screen.getByRole('button', { name: 'Оформить выкуп' });
	expect(screen.queryByRole('button', { name: /Выдать/ })).toBeNull();
	expect(screen.queryByRole('textbox', { name: 'Копий акта' })).toBeNull();
	expect(confirm).toBeDisabled();
	await ui.type(screen.getByRole('textbox', { name: /Сумма выкупа/ }), '4000');
	await ui.type(screen.getByRole('textbox', { name: /Пояснение к выкупу/ }), 'На запчасти');
	expect(confirm).toBeDisabled();
	const diagnostic = screen.getByRole('textbox', { name: /Стоимость диагностики/ });
	await ui.clear(diagnostic);
	await ui.type(diagnostic, '800');
	expect(confirm).toBeDisabled();
	await outcome(ui, 'Иван', 'Мастер');
	await ui.click(take()!);
	expect(confirm).toBeDisabled();
	expect(screen.queryByRole('radio', { name: /Оставить в долг/ })).toBeNull();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onissue).not.toHaveBeenCalled();
	await ui.click(take()!);
	expect(confirm).toBeEnabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onissue).toHaveBeenCalledExactlyOnceWith(
		expect.objectContaining({
			buyout: {
				amount: 400_000,
				reason: 'На запчасти',
				diagnostic_price: 80_000,
				master_user_id: 5
			},
			payment: 30_000,
			printAct: false
		})
	);
});

it('бесплатная диагностика при выкупе не требует мастера', async () => {
	const { ui, onissue } = show(0);
	await outcome(ui, 'Выкуп сервисом');
	await ui.type(screen.getByRole('textbox', { name: /Сумма выкупа/ }), '4000');
	await ui.type(screen.getByRole('textbox', { name: /Пояснение к выкупу/ }), 'На запчасти');
	await ui.click(screen.getByRole('button', { name: 'Оформить выкуп' }));
	expect(onissue).toHaveBeenCalledExactlyOnceWith({
		buyout: { amount: 400_000, reason: 'На запчасти', diagnostic_price: 0, master_user_id: null },
		payment: null,
		printAct: false
	});
});

it('при выкупе прежние работы сохраняются, только диагностика влияет на выручку', async () => {
	const { ui, props, rerender } = show(0);
	await rerender({ ...props, order: { ...props.order, work_done: 'Чистка' } });
	await outcome(ui, 'Выкуп сервисом');
	expect(screen.queryByText(/Какая запись о работах будет заменена/)).toBeNull();
	expect(screen.getByText(/В выручку войдёт только стоимость диагностики/)).toBeVisible();
});
