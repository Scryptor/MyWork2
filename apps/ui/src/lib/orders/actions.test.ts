import type { AppSettings } from '$api/AppSettings';
import type { Order } from '$api/Order';
import type { ServerInfo } from '$api/ServerInfo';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { resetSession } from '#lib/app/session-reset.js';
import { app } from '#lib/app/context.svelte.js';
import { order, POINTS, STATUSES, user } from '#lib/app/fixtures.test-helper.js';
import { __resetHotkeysForTests } from '#lib/design/hotkeys.svelte.js';
import { DEFAULT_PRINT_SETTINGS, printSettings } from '#lib/print/settings.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { closeEditor, OrderActions, unsavedText } from './actions.svelte.js';
import {
	createOrderEditor,
	type Conflict,
	type OrderEditor,
	type OrderField
} from './editor.svelte.js';
import type { OrderPaymentsState } from './payments.svelte.js';
import { settlement } from './payments.test-helper.js';

const complaint = {
	complaint: 'Снова не включается',
	request_key: '1'.repeat(32),
	device_id: '1'.repeat(32),
	device_version: 1,
	confirm_open: false
};
const pending = {
	device_id: complaint.device_id,
	device_version: 2,
	related_order_id: 9,
	warranty_state: 'pending' as const,
	conclusion: ''
};
const orders = vi.hoisted(() => ({
	issueOrder: vi.fn(),
	updateOrder: vi.fn(),
	getOrder: vi.fn(),
	changeStatus: vi.fn(),
	acceptWarrantyCase: vi.fn()
}));
vi.mock('#lib/api/orders.js', async (original) => ({
	...(await original<typeof import('#lib/api/orders.js')>()),
	...orders
}));
const getSettings = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/catalogs.js', async (original) => ({
	...(await original<typeof import('#lib/api/catalogs.js')>()),
	getSettings
}));

// Printing itself is `print.svelte.ts`'s (tested there): here only what the order asks of it.
const print = vi.hoisted(() => ({ printDocument: vi.fn(async () => {}), openPreview: vi.fn() }));
vi.mock('#lib/print/print.svelte.js', async (original) => ({
	...(await original<typeof import('#lib/print/print.svelte.js')>()),
	...print
}));

/** An editor whose flush ends as given: saved, failed with an error, or with a disputed field. */
function editor(o: Order, end: 'saved' | 'error' | 'conflict') {
	const conflicts = new Map<OrderField, Conflict>(
		end === 'conflict' ? [['work_done', { mine: 'Моё', theirs: 'Чужое' }]] : []
	);
	const error = end === 'error' ? new ApiError(0, 'network', 'Нет связи с сервером', null) : null;
	return {
		order: o,
		conflicts,
		autosave: { error },
		flush: vi.fn(async () => end === 'saved'),
		dispose: vi.fn()
	} as unknown as OrderEditor & { dispose: ReturnType<typeof vi.fn> };
}

const settle = async () => {
	for (let i = 0; i < 10; i++) await Promise.resolve();
};

afterEach(() => {
	for (const t of toast.items) toast.dismiss(t.id);
});

describe('closeEditor', () => {
	it('saves what is left and stops quietly', async () => {
		const ed = editor(order(5), 'saved');
		closeEditor(ed);
		await settle();
		expect(ed.flush).toHaveBeenCalled();
		expect(ed.dispose).toHaveBeenCalled();
		expect(toast.items).toEqual([]);
	});

	it('a failed save is told', async () => {
		closeEditor(editor(order(5), 'error'));
		await settle();
		expect(toast.items.map((t) => t.message)).toEqual([
			'Изменения № 5 не сохранены: Нет связи с сервером'
		]);
	});

	it('a conflict left undecided is told too: the disputed values are not saved', async () => {
		const ed = editor(order(5), 'conflict');
		closeEditor(ed);
		await settle();
		expect(toast.items.map((t) => [t.message, t.tone])).toEqual([
			['Изменения № 5 не сохранены: Заказ изменили на другом компьютере', 'danger']
		]);
		expect(unsavedText(ed)).toBe('Изменения № 5 не сохранены: Заказ изменили на другом компьютере');
		expect(ed.dispose).toHaveBeenCalled();
	});
});

describe('printing an order', () => {
	const ISSUED = 4;
	beforeEach(() => {
		app.set({
			server: {} as ServerInfo,
			me: user({ permissions: ['orders_edit', 'orders_create'] }),
			statuses: STATUSES,
			points: POINTS,
			settings: { issue_required: [], default_warranty: '' } as unknown as AppSettings
		});
	});
	afterEach(() => {
		vi.clearAllMocks();
		app.reset();
		printSettings.set(DEFAULT_PRINT_SETTINGS);
		localStorage.clear();
		__resetHotkeysForTests();
	});

	/** An editor of `o` whose saves are done; `run` answers with `after` (the issued order). */
	function shown(o: Order, after: Order = o, open = vi.fn()) {
		const flush = vi.fn(async () => true);
		const ed = {
			order: o,
			current: o,
			conflicts: new Map(),
			autosave: { error: null, flush: vi.fn(async () => {}) },
			flush,
			run: vi.fn(async () => after),
			dispose: vi.fn()
		} as unknown as OrderEditor;
		return { actions: new OrderActions(() => ed, undefined, open), flush, open };
	}
	const ctrlP = () =>
		document.body.dispatchEvent(
			new KeyboardEvent('keydown', {
				key: 'p',
				code: 'KeyP',
				ctrlKey: true,
				bubbles: true,
				cancelable: true
			})
		);

	it('Ctrl/⌘P prints the intake act of an order in work and the issue act of an issued one', async () => {
		const inWork = shown(order(7, { status_id: 2 }));
		const stop = inWork.actions.printShortcut();
		ctrlP();
		await settle();
		expect(print.printDocument).toHaveBeenLastCalledWith('intake_act', { orderId: 7 });
		stop?.();

		shown(
			order(8, { status_id: ISSUED, issued_at: '2026-11-20T12:00:00' })
		).actions.printShortcut();
		ctrlP();
		await settle();
		expect(print.printDocument).toHaveBeenLastCalledWith('issue_act', { orderId: 8 });
	});

	it('what is typed is saved before the server makes the document', async () => {
		const { actions, flush } = shown(order(7));
		let savedFirst = false;
		print.printDocument.mockImplementationOnce(async () => {
			savedFirst = flush.mock.calls.length === 1;
		});
		await actions.print('sticker');
		expect(savedFirst).toBe(true);
		expect(print.printDocument).toHaveBeenCalledWith('sticker', { orderId: 7 });
	});

	it('what is typed is not saved: nothing is printed and the notice says why', async () => {
		const ed = editor(order(7), 'error');
		const actions = new OrderActions(() => ed);
		await actions.print('sticker');
		expect(print.printDocument).not.toHaveBeenCalled();
		expect(toast.items.map((t) => [t.message, t.tone])).toEqual([
			[
				'Не напечатано: изменения № 7 не сохранены (Нет связи с сервером). Документ напечатался бы без них',
				'danger'
			]
		]);
	});

	it('the preview still opens over an unsaved order, with a warning that it shows what is saved', async () => {
		const ed = editor(order(7), 'conflict');
		const actions = new OrderActions(() => ed);
		await actions.preview('intake_act', ['intake_act', 'sticker']);
		expect(print.openPreview).toHaveBeenCalledWith('intake_act', { orderId: 7 }, [
			'intake_act',
			'sticker'
		]);
		expect(toast.items.map((t) => [t.message, t.tone])).toEqual([
			[
				'В предпросмотре — сохранённый заказ: изменения № 7 не сохранены (Заказ изменили на другом компьютере)',
				'neutral'
			]
		]);
	});

	const issueValues = {
		printAct: true,
		work_done: '',
		master_user_id: null,
		final_price: null,
		discount_rule: { amount: 0 },
		urgency_rule: { amount: 0 },
		payment: null,
		warranty: ''
	};
	it('печатает акт только после сохранения выдачи с выбранным числом копий', async () => {
		const o = order(7, { status_id: 3 });
		const { actions } = shown(o, { ...o, status_id: ISSUED, version: 2 });
		actions.issueOpen = true;
		await actions.issue({ ...issueValues, copies: 3 });
		await settle();
		expect(actions.issueOpen).toBe(false);
		expect(print.printDocument).toHaveBeenCalledExactlyOnceWith(
			'issue_act',
			{ orderId: 7 },
			{ copies: 3 }
		);
	});

	it('«Выдать без печати» пропускает акт только у текущего заказа', async () => {
		const o = order(7, { status_id: 3 });
		const issued = { ...o, status_id: ISSUED, version: 2 };
		await shown(o, issued).actions.issue({ ...issueValues, printAct: false });
		await settle();
		expect(print.printDocument).not.toHaveBeenCalled();
		const other = order(8, { status_id: 3 });
		await shown(other, { ...other, status_id: ISSUED, version: 2 }).actions.issue(issueValues);
		await settle();
		expect(print.printDocument).toHaveBeenCalledExactlyOnceWith('issue_act', { orderId: 8 });
	});
	/** The statuses of the program with «Принят по гарантии» (id 6), written as `name`. */
	const withWarranty = (name: string) =>
		app.set({
			server: {} as ServerInfo,
			me: user({ permissions: ['orders_edit', 'orders_create'] }),
			statuses: [
				...STATUSES,
				{
					id: 6,
					name,
					warranty_intake: true,
					kind: 'open',
					color: 'teal',
					sort_order: 6,
					archived: false
				}
			],
			points: POINTS,
			settings: { issue_required: [], default_warranty: '' } as unknown as AppSettings
		});

	it('после отказа при гарантийном обращении печатает обычный акт выдачи', async () => {
		withWarranty('Принят по гарантии');
		const o = order(8, { status_id: 6 });
		await shown(o, { ...o, status_id: ISSUED, version: 3 }).actions.issue({
			printAct: true,
			payment: null,
			without_repair: {
				outcome: 'declined',
				reason: 'Отказ',
				diagnostic_price: 0,
				master_user_id: null
			}
		});
		await settle();
		expect(print.printDocument).toHaveBeenCalledExactlyOnceWith('issue_act', { orderId: 8 });
	});

	it('issued from «Принят по гарантии»: the issue act after warranty', async () => {
		withWarranty('Принят по гарантии');
		// The warranty intake kept the first issue date.
		const o = order(8, { status_id: 6, issued_at: '2026-11-01T10:00:00' });
		await shown(o, { ...o, status_id: ISSUED, version: 2 }).actions.issue(issueValues);
		await settle();
		expect(print.printDocument).toHaveBeenCalledExactlyOnceWith('warranty_issue_act', {
			orderId: 8
		});
	});

	it('переименованный гарантийный статус сохраняет выбор акта', async () => {
		withWarranty('Повторное обращение');
		const o = order(8, { status_id: 6, issued_at: '2026-11-01T10:00:00' });
		await shown(o, { ...o, status_id: ISSUED, version: 2 }).actions.issue(issueValues);
		await settle();
		expect(print.printDocument).toHaveBeenCalledExactlyOnceWith('warranty_issue_act', {
			orderId: 8
		});
	});

	it('issued again after «Вернуть в работу»: the ordinary issue act, though it has an issue date', async () => {
		withWarranty('Принят по гарантии');
		const o = order(8, { status_id: 3, issued_at: '2026-11-01T10:00:00' });
		await shown(o, { ...o, status_id: ISSUED, version: 2 }).actions.issue(issueValues);
		await settle();
		expect(print.printDocument).toHaveBeenCalledExactlyOnceWith('issue_act', { orderId: 8 });
	});

	it('у гарантийного обращения после диагностики печатается акт по решению', async () => {
		for (const state of ['covered', 'extras', 'rejected'] as const) {
			print.printDocument.mockClear();
			const o = order(19, { status_id: 3, device: { ...pending, warranty_state: state } });
			await shown(o, { ...o, status_id: ISSUED, version: 2 }).actions.issue(issueValues);
			await settle();
			expect(print.printDocument).toHaveBeenCalledExactlyOnceWith(
				state === 'rejected' ? 'issue_act' : 'warranty_issue_act',
				{ orderId: 19 }
			);
		}
	});
	it('в ожидании решения закрыта выдача, по Ctrl+P печатается гарантийный приём', async () => {
		const { actions } = shown(order(19, { status_id: 3, device: pending }));
		actions.openIssue();
		expect(actions.issueOpen).toBe(false);
		const stop = actions.printShortcut();
		ctrlP();
		await settle();
		expect(print.printDocument).toHaveBeenLastCalledWith('warranty_intake_act', { orderId: 19 });
		stop?.();
	});
	it('без права нового приёма остаётся только возврат в работу', () => {
		app.set({
			server: {} as ServerInfo,
			me: user({ permissions: ['orders_edit'] }),
			statuses: STATUSES,
			points: POINTS,
			settings: {} as AppSettings
		});
		const { actions } = shown(order(9, { status_id: ISSUED }));
		expect(actions.menuItems).toMatchObject([{ label: 'Вернуть в работу…', disabled: false }]);
	});

	it('не печатает акт предыдущего сотрудника после смены сеанса при переходе', async () => {
		const o = order(9, { status_id: ISSUED });
		const target = shown(
			o,
			o,
			vi.fn(async () => resetSession())
		);
		orders.acceptWarrantyCase.mockResolvedValueOnce(order(19, { device: pending }));
		await target.actions.acceptWarranty(complaint);
		expect(target.open).toHaveBeenCalledWith(19);
		expect(print.printDocument).not.toHaveBeenCalled();
	});

	it('сбой перехода после приёма показывает номер созданного заказа без повтора записи', async () => {
		const o = order(9, { status_id: ISSUED });
		const target = shown(o, o, vi.fn().mockRejectedValue(new Error('Не удалось перейти')));
		orders.acceptWarrantyCase.mockResolvedValueOnce(order(19, { device: pending }));
		await target.actions.acceptWarranty(complaint);
		expect(orders.acceptWarrantyCase).toHaveBeenCalledTimes(1);
		expect(toast.items.some((i) => i.tone === 'danger' && i.message.includes('№ 19'))).toBe(true);
		expect(print.printDocument).toHaveBeenCalledWith('warranty_intake_act', { orderId: 19 });
	});

	it('the warranty case prints its intake act when «Печатать акт приёма по гарантии» is on', async () => {
		const o = order(9, { status_id: ISSUED, issued_at: '2026-11-20T12:00:00' });
		const on = shown(o);
		const child = order(19, { device: pending });
		orders.acceptWarrantyCase.mockResolvedValueOnce(child).mockResolvedValueOnce(child);
		await on.actions.acceptWarranty(complaint);
		expect(on.open).toHaveBeenCalledWith(19);
		expect(orders.acceptWarrantyCase).toHaveBeenCalledWith(o.id, o.version, complaint);
		await settle();
		expect(print.printDocument).toHaveBeenCalledWith('warranty_intake_act', { orderId: 19 });

		vi.clearAllMocks();
		printSettings.set({ onIntake: { act: false } });
		await shown(o).actions.acceptWarranty(complaint);
		await settle();
		expect(print.printDocument).not.toHaveBeenCalled();
	});
});

describe('payments at issue', () => {
	const initial = order(7, { status_id: 3, prepayment: 10_000, final_price: 350_000 });
	const issued = { ...initial, status_id: 4, issued_at: '2026-11-25T10:00:00', version: 2 };
	const values = {
		printAct: false,
		work_done: '',
		master_user_id: null,
		final_price: 350_000,
		discount_rule: { amount: 0 },
		urgency_rule: { amount: 0 },
		warranty: '',
		payment: 300_000
	};

	beforeEach(() => {
		getSettings.mockResolvedValue({ client_part_warranty: 'Условия при входе.' });
		app.set({
			server: {} as ServerInfo,
			me: user({ permissions: ['orders_edit', 'orders_create'] }),
			statuses: STATUSES,
			points: POINTS,
			settings: {
				issue_required: [],
				default_warranty: '',
				client_part_warranty: 'Условия при входе.'
			} as unknown as AppSettings
		});
		orders.issueOrder.mockResolvedValue({ order: issued, replayed: false });
		orders.getOrder.mockResolvedValue(issued);
		orders.changeStatus.mockResolvedValue({ ...issued, status_id: 3, version: 3 });
	});

	afterEach(() => {
		app.reset();
		vi.clearAllMocks();
		printSettings.set(DEFAULT_PRINT_SETTINGS);
		localStorage.clear();
	});

	function setup(o = initial) {
		const ed = createOrderEditor(o);
		let shown: OrderEditor | null = ed;
		const load = vi.fn(async () => {});
		const payments = {
			orderId: 7,
			payments: [],
			loaded: true,
			loading: false,
			error: null as string | null,
			adding: false,
			paid: 50_000,
			prepayment: 10_000,
			revision: 0,
			isRemoving: () => false,
			load,
			add: vi.fn(),
			remove: vi.fn(),
			detach: vi.fn()
		};
		const read = (): OrderPaymentsState => payments;
		const actions = new OrderActions(() => shown, read);
		function switchOrder() {
			shown = createOrderEditor(order(8));
			payments.orderId = 8;
		}
		return { ed, actions, payments, load, switchOrder };
	}

	it('смена статуса не снимает выдачу, оформленную коллегой', async () => {
		const { actions, ed } = setup();
		orders.changeStatus.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
		orders.getOrder.mockResolvedValueOnce(issued);
		await actions.pickStatus(2, 3);
		expect(orders.changeStatus).toHaveBeenCalledExactlyOnceWith(7, 1, { status_id: 2 });
		expect(ed.order).toMatchObject({ status_id: 4, version: 2 });
		expect(toast.items).toContainEqual(
			expect.objectContaining({
				tone: 'danger',
				message: 'Статус не изменён: Статус уже изменили на другом компьютере. Проверьте заказ'
			})
		);
		expect(toast.items.some(({ action }) => action)).toBe(false);
	});

	it('из меню не повторяет смену статуса после чужой правки модели', async () => {
		const { actions, ed } = setup();
		orders.changeStatus.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
		orders.getOrder.mockResolvedValueOnce({ ...initial, model: 'Новая модель', version: 2 });
		await actions.pickStatus(2, 3, { expectedVersion: 1, active: () => true });
		expect(orders.changeStatus).toHaveBeenCalledExactlyOnceWith(7, 1, { status_id: 2 });
		expect(ed.order).toMatchObject({ model: 'Новая модель', version: 2, status_id: 3 });
		expect(toast.items.some(({ action }) => action)).toBe(false);
	});

	it('при уходе со страницы во время сохранения отменяет ещё не отправленные команды', async () => {
		const { actions } = setup();
		let active = true;
		const current = () => active;
		const status = actions.pickStatus(2, 3, { expectedVersion: 1, active: current });
		const printing = actions.print('sticker', undefined, current);
		const preview = actions.preview('sticker', ['sticker'], undefined, current);
		active = false;
		await Promise.all([status, printing, preview]);
		expect(orders.changeStatus).not.toHaveBeenCalled();
		expect(print.printDocument).not.toHaveBeenCalled();
		expect(print.openPreview).not.toHaveBeenCalled();
	});

	it('повторяет смену статуса после чужой правки модели', async () => {
		const { actions, ed } = setup();
		const changed = { ...initial, model: 'Новая модель', version: 2 };
		orders.changeStatus
			.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null))
			.mockResolvedValueOnce({ ...changed, status_id: 2, version: 3 });
		orders.getOrder.mockResolvedValueOnce(changed);
		await actions.pickStatus(2, 3);
		expect(orders.changeStatus).toHaveBeenCalledTimes(2);
		expect(orders.changeStatus).toHaveBeenLastCalledWith(7, 2, { status_id: 2 });
		expect(ed.order).toMatchObject({ model: changed.model, status_id: 2 });
		expect(toast.items.some(({ action }) => action)).toBe(true);
	});

	it('после отказа первого из двух быстрых выборов отправляет второй', async () => {
		const { actions, ed } = setup();
		orders.changeStatus
			.mockRejectedValueOnce(new ApiError(422, 'validation', 'Не разрешено', null))
			.mockResolvedValueOnce({ ...initial, status_id: 1, version: 2 });
		await Promise.all([actions.pickStatus(2, 3), actions.pickStatus(1, 2)]);
		expect(orders.changeStatus.mock.calls).toEqual([
			[7, 1, { status_id: 2 }],
			[7, 1, { status_id: 1 }]
		]);
		expect(ed.order.status_id).toBe(1);
	});

	it('opening the issue dialog refreshes the payment total, including payments from another workplace', () => {
		const { actions, load } = setup();
		actions.openIssue();
		expect(actions.issueOpen).toBe(true);
		expect(load).toHaveBeenCalledOnce();
	});

	it('после отказа старого сервера не повторяет выдачу без решения', async () => {
		const { actions } = setup();
		actions.openIssue();
		const error = new ApiError(422, 'validation', 'Неизвестное поле settlement', null);
		orders.issueOrder.mockRejectedValueOnce(error);
		await expect(
			actions.issue({ ...values, payment: null, settlement: { kind: 'collectible' } })
		).rejects.toBe(error);
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 1, {
			expected_paid: 50_000,
			settlement: { kind: 'collectible' }
		});
		expect(orders.changeStatus).not.toHaveBeenCalled();
		expect(actions.issueOpen).toBe(true);
	});

	it('отправляет заключение и доплату одним запросом, не меняет заказ до выдачи', async () => {
		const { actions } = setup();
		actions.openIssue();
		const result = {
			outcome: 'diagnostics',
			reason: 'Разъём повреждён',
			diagnostic_price: 80_000,
			master_user_id: 2
		} as const;
		orders.issueOrder.mockResolvedValueOnce({ order: issued, replayed: false });
		await actions.issue({ without_repair: result, printAct: false, payment: 30_000 });
		expect(orders.updateOrder).not.toHaveBeenCalled();
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, initial.version, {
			without_repair: result,
			expected_paid: 50_000,
			payment: 30_000
		});
	});

	const changed = { ...initial, version: 2, final_price: 400_000, work_done: 'Замена экрана' };
	const conflict = () => new ApiError(409, 'conflict', 'Заказ изменили', null);

	it('конфликт при сохранении полей выдачи не перезаписывает правки коллеги', async () => {
		const { actions, ed } = setup();
		actions.openIssue();
		orders.updateOrder.mockRejectedValueOnce(conflict());
		orders.getOrder.mockResolvedValueOnce(changed);
		await expect(actions.issue({ ...values, work_done: 'Чистка' })).rejects.toMatchObject({
			code: 'conflict'
		});
		expect(orders.updateOrder).toHaveBeenCalledExactlyOnceWith(7, 1, { work_done: 'Чистка' });
		expect(orders.issueOrder).not.toHaveBeenCalled();
		expect(ed.order).toEqual(changed);
		expect(actions.issueOpen).toBe(true);
	});

	it('правка без изменений вернула новую цену вместо 409 — нужна повторная проверка', async () => {
		const { actions, ed } = setup();
		actions.openIssue();
		orders.updateOrder.mockResolvedValueOnce(changed);
		await expect(actions.issue({ ...values, work_done: changed.work_done })).rejects.toMatchObject({
			code: 'conflict'
		});
		expect(ed.order.final_price).toBe(changed.final_price);
		expect(orders.issueOrder).not.toHaveBeenCalled();
		expect(actions.issueOpen).toBe(true);
	});

	it('если после конфликта не удалось загрузить заказ, выдача не повторяется', async () => {
		const { actions } = setup();
		actions.openIssue();
		orders.issueOrder.mockRejectedValueOnce(conflict());
		orders.getOrder.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
		await expect(actions.issue(values)).rejects.toThrow('Не удалось загрузить изменения');
		expect(orders.issueOrder).toHaveBeenCalledTimes(1);
		expect(actions.issueOpen).toBe(true);
	});

	it('собственное автосохранение перед выдачей не требует повторного подтверждения', async () => {
		const { actions, ed } = setup();
		ed.autosave.edit('work_done', 'Чистка ');
		actions.openIssue();
		orders.updateOrder.mockResolvedValueOnce({ ...initial, version: 2, work_done: 'Чистка' });
		await actions.issue({ ...values, work_done: 'Чистка' });
		expect(orders.updateOrder).toHaveBeenCalledTimes(1);
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 2, {
			payment: 300_000,
			expected_paid: 50_000
		});
	});

	it('спор при автосохранении нужно разрешить до выдачи', async () => {
		const { actions, ed } = setup();
		ed.autosave.edit('work_done', 'Чистка');
		actions.openIssue();
		orders.updateOrder.mockRejectedValueOnce(conflict());
		orders.getOrder.mockResolvedValueOnce(changed);
		await expect(actions.issue({ ...values, work_done: 'Чистка' })).rejects.toThrow('не сохранены');
		expect(ed.conflicts.has('work_done')).toBe(true);
		expect(orders.updateOrder).toHaveBeenCalledTimes(1);
		expect(orders.issueOrder).not.toHaveBeenCalled();
	});

	it('конфликт при выдаче после сохранения требует подтверждения новой суммы', async () => {
		const { actions, ed } = setup();
		actions.openIssue();
		orders.updateOrder.mockResolvedValueOnce({ ...initial, version: 2, work_done: 'Чистка' });
		orders.issueOrder.mockRejectedValueOnce(conflict());
		orders.getOrder.mockResolvedValueOnce({ ...changed, version: 3 });
		await expect(actions.issue({ ...values, work_done: 'Чистка' })).rejects.toMatchObject({
			code: 'conflict'
		});
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 2, {
			payment: 300_000,
			expected_paid: 50_000
		});
		expect(ed.order.final_price).toBe(400_000);
		expect(actions.issueOpen).toBe(true);
		orders.issueOrder.mockResolvedValueOnce({ order: { ...issued, version: 4 }, replayed: false });
		await actions.issue({
			...values,
			work_done: changed.work_done,
			final_price: 400_000,
			payment: 350_000
		});
		expect(orders.updateOrder).toHaveBeenCalledTimes(1);
		expect(orders.issueOrder).toHaveBeenLastCalledWith(7, 3, {
			payment: 350_000,
			expected_paid: 50_000
		});
	});

	it('известное изменение цены при открытом диалоге останавливает выдачу до запроса', async () => {
		const { actions, ed } = setup();
		actions.openIssue();
		ed.receive(changed);
		await expect(actions.issue(values)).rejects.toMatchObject({ code: 'conflict' });
		expect(orders.updateOrder).not.toHaveBeenCalled();
		expect(orders.issueOrder).not.toHaveBeenCalled();
	});

	it('после получения запчасти на другой станции нужно подтвердить новые условия выдачи', async () => {
		const { actions, ed } = setup();
		actions.openIssue();
		ed.receive({
			...initial,
			version: 2,
			client_part: 'Дисплей',
			client_part_info: { name: 'Дисплей', pending: false }
		});
		await expect(actions.issue(values)).rejects.toMatchObject({ code: 'conflict' });
		expect(orders.issueOrder).not.toHaveBeenCalled();
		expect(actions.issueOpen).toBe(true);
		await actions.issue(values);
		expect(orders.issueOrder).toHaveBeenCalledTimes(1);
	});

	it('проверяет запчасть и при совпадении выполненных работ с правкой коллеги', async () => {
		const { actions } = setup();
		actions.openIssue();
		orders.updateOrder.mockResolvedValueOnce({
			...initial,
			version: 2,
			work_done: 'Замена экрана',
			client_part: 'Дисплей',
			client_part_info: { name: 'Дисплей', pending: false }
		});
		await expect(actions.issue({ ...values, work_done: 'Замена экрана' })).rejects.toMatchObject({
			code: 'conflict'
		});
		expect(orders.issueOrder).not.toHaveBeenCalled();
	});

	it('при смене оговорки на другом компьютере сначала показывает её и сохраняет выдачу только со второй попытки', async () => {
		const { actions, ed } = setup({
			...initial,
			client_part: '',
			client_part_info: { pending: false, name: '' }
		});
		actions.openIssue();
		getSettings.mockResolvedValue({ client_part_warranty: 'Условия после изменения.' });
		await expect(actions.issue(values)).rejects.toThrow('Условия гарантии изменились');
		expect(orders.updateOrder).not.toHaveBeenCalled();
		expect(orders.issueOrder).not.toHaveBeenCalled();
		expect(ed.partWarranty.text).toBe('Условия после изменения.');
		expect(actions.issueOpen).toBe(true);
		await actions.issue(values);
		expect(orders.issueOrder).toHaveBeenCalledTimes(1);
	});

	it('пока деталь ещё ждут, выдача не запрашивает оговорку', async () => {
		const { actions } = setup({
			...initial,
			client_part_info: { pending: true, name: 'Аккумулятор' }
		});
		actions.openIssue();
		await actions.issue(values);
		expect(orders.issueOrder).toHaveBeenCalledTimes(1);
		expect(getSettings).not.toHaveBeenCalled();
	});

	it('если заказ уже выдан на другом компьютере, повторно выдать его нельзя', async () => {
		const { actions } = setup();
		actions.openIssue();
		orders.issueOrder.mockRejectedValueOnce(conflict());
		await expect(actions.issue(values)).rejects.toMatchObject({ code: 'conflict' });
		expect(orders.issueOrder).toHaveBeenCalledTimes(1);
		expect(actions.issueOpen).toBe(false);
		expect(toast.items.at(-1)?.message).toContain('уже выдан');
	});

	it('409 при сохранении работ в уже выданном заказе оставляет свой вариант для копирования', async () => {
		const { actions, load } = setup();
		actions.openIssue();
		load.mockClear();
		orders.updateOrder.mockRejectedValueOnce(conflict());
		orders.getOrder.mockResolvedValueOnce({ ...issued, work_done: 'Замена экрана' });
		await expect(actions.issue({ ...values, work_done: 'Чистка' })).rejects.toMatchObject({
			code: 'conflict'
		});
		expect(actions.issueOpen).toBe(true);
		expect(actions.issuedNotice).toContain('уже выдан');
		expect(load).toHaveBeenCalledOnce();
		await actions.issue({ ...values, work_done: 'Ещё одна попытка' });
		expect(orders.updateOrder).toHaveBeenCalledTimes(1);
		expect(orders.issueOrder).not.toHaveBeenCalled();
		expect(print.printDocument).not.toHaveBeenCalled();
	});

	it.each([null, 300_000])(
		'повтор выдачи с HTTP 200 и суммой %s не предлагает отмену и не печатает акт',
		async (payment) => {
			const { actions, ed, load } = setup();
			actions.openIssue();
			load.mockClear();
			orders.issueOrder.mockResolvedValueOnce({ order: issued, replayed: true });
			await actions.issue({ ...values, printAct: true, payment });
			expect(actions.issueOpen).toBe(false);
			expect(ed.order).toEqual(issued);
			expect(load).toHaveBeenCalledOnce();
			expect(toast.items).toHaveLength(1);
			expect(toast.items[0]?.message).toContain('уже выдан');
			if (payment !== null) expect(toast.items[0]?.message).toContain('Новый платёж не добавлен');
			expect(print.printDocument).not.toHaveBeenCalled();
			expect(toast.undoLast()).toBe(false);
			expect(orders.changeStatus).not.toHaveBeenCalled();
		}
	);

	it('после обрыва выдачи перечитывает заказ и платежи без повторной печати или выдачи', async () => {
		const { actions, ed, load } = setup();
		actions.openIssue();
		load.mockClear();
		orders.issueOrder.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
		await actions.issue({ ...values, printAct: true });
		expect(orders.issueOrder).toHaveBeenCalledOnce();
		expect(ed.order).toEqual(issued);
		expect(load).toHaveBeenCalledOnce();
		expect(actions.issueOpen).toBe(false);
		expect(print.printDocument).not.toHaveBeenCalled();
	});

	it('после обрыва связи показывает подтверждённый выкуп без предложения напечатать акт', async () => {
		const { actions } = setup();
		actions.openIssue();
		orders.issueOrder.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
		orders.getOrder.mockResolvedValueOnce({
			...issued,
			settlement: settlement('buyout', { buyout: 400_000 })
		});
		await actions.issue({
			buyout: {
				amount: 400_000,
				diagnostic_price: 50_000,
				master_user_id: 2,
				reason: 'Согласовали'
			},
			payment: null,
			printAct: false
		});
		expect(orders.issueOrder).toHaveBeenCalledOnce();
		expect(toast.items.at(-1)?.message).toContain('выкуп');
		expect(toast.items.at(-1)?.message).not.toContain('распечатать');
		expect(print.printDocument).not.toHaveBeenCalled();
	});

	it('sends payment to /issue and reads payments again', async () => {
		const { actions, load } = setup();
		expect(actions.paid).toBe(50_000);
		await actions.issue(values);
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 1, {
			payment: 300_000,
			expected_paid: 50_000
		});
		expect(load).toHaveBeenCalledOnce();
	});

	it('protects a manually entered payment with the same displayed paid total', async () => {
		const { actions } = setup();
		await actions.issue({ ...values, payment: 15_000, settlement: { kind: 'collectible' } });
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 1, {
			payment: 15_000,
			settlement: { kind: 'collectible' },
			expected_paid: 50_000
		});
	});

	it('при отказе от оплаты передаёт показанную сумму платежей вместе с выбранным статусом', async () => {
		const { actions } = setup();
		await actions.pickStatus(4, 3);
		await actions.issue({ ...values, payment: null, settlement: { kind: 'collectible' } });
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 1, {
			status_id: 4,
			settlement: { kind: 'collectible' },
			expected_paid: 50_000
		});
		expect(orders.changeStatus).not.toHaveBeenCalled();
	});

	it('сохраняет выкуп без правки полей ремонта, акта и обычной отмены', async () => {
		const { actions } = setup();
		const buyout = {
			amount: 400_000,
			diagnostic_price: 50_000,
			master_user_id: 2,
			reason: 'На запчасти'
		};
		orders.issueOrder.mockResolvedValueOnce({
			order: { ...issued, settlement: settlement('buyout', { buyout: 400_000 }) },
			replayed: false
		});
		await actions.issue({ buyout, payment: null, printAct: false });
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 1, {
			buyout,
			expected_paid: 50_000
		});
		expect(orders.updateOrder).not.toHaveBeenCalled();
		expect(print.printDocument).not.toHaveBeenCalled();
		expect(actions.menuItems).toEqual([]);
		expect(toast.items.some((item) => item.action)).toBe(false);
		await actions.print('issue_act');
		expect(print.printDocument).not.toHaveBeenCalled();
	});
	it('при нулевом остатке проверяет сумму уже внесённых платежей', async () => {
		const { actions, payments } = setup();
		payments.paid = initial.final_price!;
		await actions.issue({ ...values, payment: null });
		expect(orders.issueOrder).toHaveBeenCalledExactlyOnceWith(7, 1, { expected_paid: 350_000 });
	});

	it('the payments of a different order are not read after issue', async () => {
		const { actions, switchOrder, load } = setup();
		orders.issueOrder.mockImplementationOnce(async () => {
			switchOrder();
			return { order: issued, replayed: false };
		});
		await actions.issue(values);
		expect(load).not.toHaveBeenCalled();
	});

	it.each([false, true])(
		'undo tells that the payment stayed when the order changed=%s',
		async (changed) => {
			const { actions, load, switchOrder } = setup();
			await actions.issue(values);
			load.mockClear();
			if (changed) {
				switchOrder();
				orders.getOrder.mockResolvedValueOnce({ ...issued, version: 5 });
			}
			expect(toast.undoLast()).toBe(true);
			await vi.waitFor(() =>
				expect(toast.items.some((t) => t.message.startsWith('Платёж'))).toBe(true)
			);
			expect(orders.changeStatus).toHaveBeenCalledExactlyOnceWith(
				7,
				changed ? 5 : issued.version,
				expect.objectContaining({ status_id: 3, undo_issue_version: issued.version })
			);
			expect(load).toHaveBeenCalledTimes(changed ? 0 : 1);
			expect(toast.items.map((t) => t.message.replace(/\s/g, ' '))).toContain(
				'Платёж 3 000 ₽ остался в заказе — удалите его в разделе «Деньги», если он ошибочный'
			);
		}
	);

	it.each([false, true])(
		'отмена выдачи сообщает о платеже, если дату убрать не удалось, карточка закрыта %s',
		async (closed) => {
			app.me.permissions.push('order_dates_edit');
			const { actions, load, switchOrder } = setup();
			await actions.issue(values);
			load.mockClear();
			if (closed) switchOrder();
			orders.updateOrder.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
			expect(toast.undoLast()).toBe(true);
			await vi.waitFor(() =>
				expect(toast.items.some((t) => t.message.includes('дату выдачи'))).toBe(true)
			);
			expect(orders.changeStatus).toHaveBeenCalledOnce();
			expect(orders.updateOrder).toHaveBeenCalledExactlyOnceWith(7, 3, { issued_at: null });
			expect(load).toHaveBeenCalledTimes(closed ? 0 : 1);
			const messages = toast.items.map((t) => t.message.replace(/\s/g, ' '));
			expect(messages).toContain(
				'Платёж 3 000 ₽ остался в заказе — удалите его в разделе «Деньги», если он ошибочный'
			);
			expect(messages).toContain(
				'Выдачу отменили. Не удалось очистить дату выдачи у № 7. Нет связи'
			);
			expect(toast.items.find((t) => t.message.includes('дату выдачи'))?.tone).toBe('danger');
			expect(messages.some((m) => m.startsWith('Не удалось отменить:'))).toBe(false);
		}
	);

	it.each([false, true])(
		'отмена сохраняет исправленную коллегой дату, карточка закрыта %s',
		async (closed) => {
			app.me.permissions.push('order_dates_edit');
			const { actions, switchOrder } = setup();
			await actions.issue({ ...values, payment: null });
			if (closed) switchOrder();
			orders.changeStatus.mockResolvedValueOnce({
				...initial,
				issued_at: '2026-11-26T10:00:00',
				version: 4
			});
			expect(toast.undoLast()).toBe(true);
			await vi.waitFor(() => expect(orders.changeStatus).toHaveBeenCalledOnce());
			expect(orders.updateOrder).not.toHaveBeenCalled();
		}
	);

	it('при конфликте после отмены не повторяет очистку даты на новой версии', async () => {
		app.me.permissions.push('order_dates_edit');
		const { actions, ed } = setup();
		await actions.issue({ ...values, payment: null });
		const edited = { ...initial, issued_at: '2026-11-26T10:00:00', version: 4 };
		orders.getOrder.mockResolvedValueOnce(edited);
		orders.updateOrder.mockRejectedValueOnce(conflict());
		expect(toast.undoLast()).toBe(true);
		await vi.waitFor(() => expect(ed.order.issued_at).toBe(edited.issued_at));
		expect(orders.updateOrder).toHaveBeenCalledExactlyOnceWith(7, 3, { issued_at: null });
	});

	it('undo without payment shows no extra toast', async () => {
		const { actions, load } = setup();
		await actions.issue({ ...values, payment: null });
		load.mockClear();
		expect(toast.undoLast()).toBe(true);
		await vi.waitFor(() => expect(load).toHaveBeenCalledOnce());
		expect(toast.items).toHaveLength(0);
	});

	it('does not use a partial or unavailable total as paid', () => {
		const { actions, payments } = setup();
		payments.loading = true;
		expect(actions.paid).toBeNull();
		payments.loading = false;
		payments.error = 'Нет связи';
		expect(actions.paid).toBeNull();
		payments.error = null;
		payments.adding = true;
		expect(actions.paid).toBeNull();
	});

	it('не затирает решение коллеги при возврате в работу и повторном подтверждении', async () => {
		const { actions, ed } = setup(issued);
		actions.returnOpen = true;
		orders.changeStatus.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
		orders.getOrder.mockResolvedValueOnce({ ...initial, status_id: 2, version: 3 });
		await expect(actions.returnToWork(3)).rejects.toMatchObject({ status: 409 });
		await expect(actions.returnToWork(3)).rejects.toMatchObject({ status: 409 });
		expect(orders.changeStatus).toHaveBeenCalledExactlyOnceWith(7, 2, { status_id: 3 });
		expect(ed.order).toMatchObject({ status_id: 2, version: 3 });
	});

	it('returning to work and undoing the return read the restaged payments', async () => {
		const { actions, load } = setup(issued);
		await actions.returnToWork(3);
		expect(load).toHaveBeenCalledTimes(1);
		expect(toast.undoLast()).toBe(true);
		await vi.waitFor(() => expect(load).toHaveBeenCalledTimes(2));
		expect(orders.changeStatus).toHaveBeenLastCalledWith(7, 3, {
			status_id: 4,
			stamp_issued_at: false
		});
	});

	it('restages in the payment panel when an open status is picked on an issued order', async () => {
		const { actions, load } = setup(issued);
		await actions.pickStatus(3, 4);
		expect(load).toHaveBeenCalledOnce();
	});

	it('приём нового заказа не меняет редактор и расчёт выданного ремонта', async () => {
		const { actions, ed, load } = setup(issued);
		orders.acceptWarrantyCase.mockResolvedValueOnce(
			order(19, { device: { ...pending, related_order_id: issued.id } })
		);
		await actions.acceptWarranty(complaint);
		expect(load).not.toHaveBeenCalled();
		expect(ed.order).toEqual(issued);
	});

	it('a payment changing while issue waits for autosave needs a new confirmation', async () => {
		const { actions, payments, ed } = setup();
		vi.spyOn(ed, 'flush').mockImplementationOnce(async () => {
			payments.paid += 10_000;
			return true;
		});
		await expect(actions.issue(values)).rejects.toThrow();
		expect(orders.issueOrder).not.toHaveBeenCalled();
	});
});
