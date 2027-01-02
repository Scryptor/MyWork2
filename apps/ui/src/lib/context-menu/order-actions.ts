import type { MasterUser } from '$api/MasterUser';
import type { OrderListItem } from '$api/OrderListItem';
import type { OrderPatch } from '$api/OrderPatch';
import type { Permission } from '$api/Permission';
import type { Status } from '$api/Status';
import { statusHue } from '#lib/design/status-colors.js';
import { orderMasterChoices, masterOf } from '#lib/orders/masters.js';
import type { PanelAction } from '#lib/orders/panel.svelte.js';
import { isDebt, remaining } from '#lib/orders/view.js';
import type { Commands, ResolvedItem } from './types.js';

interface Options {
	permissions: readonly Permission[];
	userId: number | null;
	masters: MasterUser[];
	statuses: Status[];
	focus: (action: PanelAction) => unknown;
	patch: (change: OrderPatch) => unknown;
}
export function orderActions(
	o: OrderListItem,
	{ permissions, userId, masters, statuses, focus, patch }: Options
) {
	const can = (p: Permission) => permissions.includes(p);
	const kind = statuses.find((s) => s.id === o.status_id)?.kind;
	const issued = kind === 'issued';
	const boughtOut = o.settlement?.kind === 'buyout';
	const editable = can('orders_edit') && !o.deleted_at;
	const canChange = editable && !boughtOut && !!kind;
	const warranty = o.details?.warranty_state;
	const pending = warranty === 'pending';
	const cash =
		!!kind && can('cash') && !o.deleted_at && !boughtOut && !pending && warranty !== 'covered';
	const free = o.master_user_id === null && !/\p{Alphabetic}/u.test(o.master);
	const conditions = [
		kind && (issued ? 'issued' : 'active'),
		kind === 'ready' && 'ready',
		free && 'free',
		o.client_phone && 'phone',
		isDebt(o.settlement, remaining(o, o.paid)) && 'debt',
		warranty && 'warranty',
		o.need_parts && 'parts',
		o.need_call && 'call'
	].filter((s): s is string => !!s);
	const commands: Commands = {
		comment: editable && { run: () => focus({ kind: 'comment' }) },
		parts: editable && can('stock_view') && { run: () => focus({ kind: 'parts' }) },
		delete: can('orders_delete') &&
			!boughtOut &&
			!o.deleted_at && { danger: true, run: () => focus({ kind: 'delete' }) },
		warranty: canChange &&
			issued &&
			can('orders_create') && { run: () => focus({ kind: 'warranty' }) },
		resume: canChange && issued && { run: () => focus({ kind: 'resume' }) },
		issue: canChange && !issued && !pending && { run: () => focus({ kind: 'issue' }) },
		prepay: cash && !issued && { run: () => focus({ kind: 'prepay' }) },
		pay: cash && issued && { run: () => focus({ kind: 'pay' }) }
	};
	if (canChange && !issued) {
		const children: ResolvedItem[] = [];
		for (const s of statuses) {
			if (s.archived || (s.warranty_intake && !warranty) || (s.kind === 'issued' && pending))
				continue;
			const own = s.id === o.status_id;
			const pick = {
				label: s.name,
				dot: statusHue(s.color),
				checked: own,
				disabled: own,
				run: () => focus({ kind: 'status', statusId: s.id })
			};
			children.push(pick);
			if (!own) commands['status:' + s.id] = pick;
		}
		commands.status = { children };
	}
	if (editable && !boughtOut) {
		const chooser = orderMasterChoices(masters, can('order_master_assign'), userId, o);
		const items = chooser.items
			.filter((i) => !i.disabled)
			.map((i) => {
				const id = masterOf(i.value);
				const own = id === null ? free : id === o.master_user_id;
				return {
					id,
					label: i.label,
					checked: own,
					disabled: own,
					run: () => patch({ master_user_id: id })
				};
			});
		const mine = items.find((i) => userId !== null && i.id === userId && !i.disabled);
		if (!chooser.disabled && mine) commands.take = { run: mine.run };
		if (can('order_master_assign')) commands.assign = { children: items };
	}
	if (editable) {
		const call = {
			label: 'Позвонить',
			checked: o.need_call,
			run: () => patch({ need_call: !o.need_call })
		};
		const parts = {
			label: 'Заказать запчасть',
			checked: o.need_parts,
			run: () => patch({ need_parts: !o.need_parts })
		};
		commands.marks = { children: [call, parts] };
		commands.callFlag = { checked: call.checked, run: call.run };
		commands.partsFlag = { checked: parts.checked, run: parts.run };
	}
	return { conditions, commands };
}
