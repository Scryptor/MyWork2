import type { CashLine } from '$api/CashLine';
import type { Action } from '#lib/cash/OperationDialog.svelte';
import { methods, operationLabel, type cashAccess } from '#lib/cash/view.js';
import { formatDate, formatPaymentTime } from '#lib/format/date.js';
import { formatMoney } from '#lib/format/money.js';
import { dialNumber } from '#lib/format/phone.js';
import { copyTemplate } from './clipboard.svelte.js';
import { getMenuClient } from './contacts.js';
import { textEntry } from './templates.js';
import type { RowContext } from './types.js';

type CashAccess = ReturnType<typeof cashAccess>;
export function cashOperation(row: CashLine, access: CashAccess) {
	if (row.refundable > 0 && access.refund) return 'refund';
	if (row.can_reverse && (row.kind === 'refund' ? access.refund : access.manage)) return 'reverse';
	return null;
}
interface CashActions {
	onaction?: (a: Action) => void;
	onorder: (id: number) => void;
	onemployee?: (employee: string) => void;
	scope?: number | null;
}
export function cashMenu(
	row: CashLine,
	access: CashAccess | null,
	{ onaction, onorder, onemployee, scope }: CashActions
): RowContext {
	const operation = access && onaction && cashOperation(row, access);
	const order = row.order_id;
	const shift = row.kind === 'shift_open' || row.kind === 'shift_close';
	const when = [formatDate(row.day), row.payment_time ? formatPaymentTime(row.payment_time) : ''];
	const neutral = row.target_point_id !== null && scope === null;
	const amount = shift ? row.counted : neutral ? Math.abs(row.amount) : row.amount;
	return {
		section: 'cash',
		conditions: order === null ? [] : ['order'],
		fields: {
			'касса.номер': String(row.id),
			'касса.дата': when.filter(Boolean).join(' '),
			'касса.вид': operationLabel(row),
			'касса.сумма': amount === null ? '' : formatMoney(amount),
			'касса.способ': shift ? '' : methods[row.method ?? 'unknown'],
			'касса.статья': row.category,
			'касса.сотрудник': row.employee || 'Без входа',
			'касса.точка': [row.point, row.target_point].filter(Boolean).join(' → '),
			'касса.контрагент': row.contact,
			'касса.примечание': row.note,
			'заказ.номер': order === null ? '' : String(order)
		},
		commands: {
			order: order !== null && { run: () => onorder(order) },
			employee: onemployee && { run: () => onemployee(row.employee) },
			refund: operation === 'refund' &&
				onaction && {
					run: () => onaction({ kind: 'refund', point: row.point_id, source: row })
				},
			reverse: operation === 'reverse' &&
				onaction && {
					label: row.kind === 'refund' ? 'Отменить возврат…' : 'Отменить операцию…',
					danger: true,
					run: () => onaction({ kind: 'reverse', point: row.point_id, source: row })
				}
		}
	};
}

interface Debt {
	id: number;
	client_id: number;
	client_name: string;
	remaining: number | null;
	review: boolean;
}
interface DebtActions {
	open: () => unknown;
	client?: () => unknown;
	pay?: () => unknown;
	line: string;
	valid: () => boolean;
}
export function debtMenu(row: Debt, { open, client, pay, line, valid }: DebtActions): RowContext {
	const confirmed = !row.review && row.remaining !== null && row.remaining > 0;
	const menu: RowContext = {
		section: 'debts',
		valid,
		fields: {
			'отчёт.строка': line,
			'заказ.номер': String(row.id),
			'клиент.фио': row.client_name,
			'долг.сумма': confirmed && row.remaining !== null ? formatMoney(row.remaining) : ''
		},
		conditions: confirmed ? ['debt'] : ['review'],
		lazy: client ? ['клиент.телефон'] : [],
		async loadFields(_, signal) {
			const person = await getMenuClient(row.client_id, signal);
			const main = person.phones[0];
			return { 'клиент.телефон': main ? dialNumber(main.phone, main.country) : '' };
		},
		commands: {
			order: { run: open },
			client: client && { run: client },
			phone: client && {
				run: () => copyTemplate(menu, textEntry('Телефон клиента', '{клиент.телефон}'))
			},
			pay: confirmed && pay && { run: pay }
		}
	};
	return menu;
}
