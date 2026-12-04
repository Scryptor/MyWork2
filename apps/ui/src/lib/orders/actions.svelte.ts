// What the panel and the full card do with their open order (spec 6.2–6.4): the status with «Отменить»,
// «Выдать», «Вернуть в работу», «Принять по гарантии». Every write goes through the order's editor.
import { tick } from 'svelte';
import type { DocumentKind } from '$api/DocumentKind';
import type { NewWarrantyCase } from '$api/NewWarrantyCase';
import type { OrderPatch } from '$api/OrderPatch';
import type { Status } from '$api/Status';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { acceptWarrantyCase, changeStatus, issueOrder, updateOrder } from '#lib/api/orders.js';
import { app } from '#lib/app/context.svelte.js';
import { undo } from '#lib/app/undo.svelte.js';
import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
import { formatMoney } from '#lib/format/money.js';
import { ru } from '#lib/i18n/ru.js';
import {
	issueKind,
	openPreview,
	printDocument,
	printShortcut,
	shortcutKind
} from '#lib/print/print.svelte.js';
import { printSettings } from '#lib/print/settings.svelte.js';
import type { MenuItem } from '#lib/ui/DropdownMenu.svelte';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { revertIssue, revertStatus, saveErrorText, type OrderEditor } from './editor.svelte.js';
import type { OrderPaymentsState } from './payments.svelte.js';
import type { IssueValues } from './IssueDialog.svelte';

const t = ru.order;

/** Why the order's own changes are not saved: the failed save, or a conflict waiting for a choice. */
function unsavedReason(ed: OrderEditor): string {
	return ed.conflicts.size > 0 ? t.conflictTitle : (ed.lost ?? saveErrorText(ed.autosave.error));
}

/** «Изменения № N не сохранены: …». */
export function unsavedText(ed: OrderEditor): string {
	return t.unsaved(ed.order.id, unsavedReason(ed));
}

/**
 * An editor that is no longer shown (another order, the screen left): what is left is saved; a failure
 * or a conflict left undecided (its values are not saved) is told; then it stops.
 */
export function closeEditor(ed: OrderEditor): void {
	void ed
		.flush()
		.then((ok) => {
			if (!ok) toast.show({ message: unsavedText(ed), tone: 'danger' });
		})
		.finally(() => ed.dispose());
}

export class OrderActions {
	readonly #editor: () => OrderEditor | null;
	readonly #payments?: () => OrderPaymentsState | null;
	/** A status picked a moment ago, shown until the server answers. */
	#picked = $state.raw<{ ed: OrderEditor; id: number } | null>(null);
	issueOpen = $state(false);
	/** The issued status picked in the status control; null: the first issued one (`issueOrder`). */
	issueTo = $state<number | null>(null);
	returnOpen = $state(false);
	warrantyOpen = $state(false);

	/** `editor`: the editor of the order shown now, read at every action and every «Отменить». */
	constructor(editor: () => OrderEditor | null, payments?: () => OrderPaymentsState | null) {
		this.#editor = editor;
		this.#payments = payments;
	}

	get editor(): OrderEditor | null {
		return this.#editor();
	}
	get payments(): OrderPaymentsState | null {
		const p = this.#payments?.();
		return p && p.orderId === this.editor?.order.id ? p : null;
	}
	get paid(): number | null {
		if (!this.#payments) return this.editor?.order.prepayment ?? 0;
		const p = this.payments;
		if (
			!p?.loaded ||
			p.loading ||
			p.error ||
			p.adding ||
			p.payments.some((row) => p.isRemoving(row.id))
		) {
			return null;
		}
		return p.paid;
	}
	async #reloadPayments(id: number): Promise<void> {
		const p = this.payments;
		if (p?.orderId === id) await p.load();
	}
	get status(): Status | undefined {
		const o = this.editor?.order;
		return o ? app.statusById(o.status_id) : undefined;
	}
	get issued(): boolean {
		return this.status?.kind === 'issued';
	}
	get canEdit(): boolean {
		return app.can('orders_edit');
	}
	/** Statuses of the status control: not archived, and the order's own. */
	get pickable(): Status[] {
		const own = this.editor?.order.status_id;
		return app.statuses.filter((s) => !s.archived || s.id === own);
	}
	/** Statuses «Вернуть в работу» offers: not issued, not archived. */
	get backToWork(): Status[] {
		return app.statuses.filter((s) => !s.archived && s.kind !== 'issued');
	}
	/** The status the control shows: the one just picked, or the order's. */
	get statusValue(): number {
		const p = this.#picked;
		const ed = this.editor;
		return p && p.ed === ed ? p.id : (ed?.order.status_id ?? 0);
	}

	/** Items of ⋯ that change the order: an issued one goes back to work or comes under warranty. */
	get menuItems(): MenuItem[] {
		if (!this.issued) return [];
		return [
			{ label: t.returnToWork, disabled: !this.canEdit, onselect: () => (this.returnOpen = true) },
			{ label: t.warrantyCase, disabled: !this.canEdit, onselect: () => (this.warrantyOpen = true) }
		];
	}

	async pickStatus(id: number, previous: number): Promise<void> {
		const ed = this.editor;
		const s = app.statusById(id);
		if (!ed || !s) return;
		// An issued status is not set here: «Выдать» checks what is required first (spec 6.4).
		if (s.kind === 'issued') {
			this.openIssue(id);
			return;
		}
		this.#picked = { ed, id };
		try {
			const o = await ed.run((v) => changeStatus(ed.order.id, v, { status_id: id }));
			if (app.statusById(previous)?.kind === 'issued') void this.#reloadPayments(o.id);
			undo.push(t.statusChanged(o.id, s.name), () => this.#undoStatus(o.id, previous));
		} catch (e) {
			toast.show({ message: t.statusFailed(errorMessage(e)), tone: 'danger' });
		} finally {
			// A later pick still waiting keeps showing.
			if (this.#picked?.ed === ed && this.#picked.id === id) this.#picked = null;
		}
	}

	/**
	 * «Отменить»: through the editor when it still shows the order, else on the newest version. Back to an
	 * issued status (after «Вернуть в работу») no new issue date is stamped.
	 */
	async #undoStatus(id: number, statusId: number): Promise<void> {
		const ed = this.editor;
		if (ed && ed.order.id === id) {
			await ed.run((v) => changeStatus(id, v, { status_id: statusId, stamp_issued_at: false }));
		} else {
			await revertStatus(id, statusId);
		}
		if (app.statusById(statusId)?.kind === 'issued') await this.#reloadPayments(id);
	}

	openIssue(statusId: number | null = null): void {
		if (!this.editor || this.issued || !this.canEdit) return;
		const p = this.payments;
		if (p && !p.loading) void p.load();
		this.issueTo = statusId;
		this.issueOpen = true;
	}

	/** «Выдать» of the dialog: what was typed goes first, then what the dialog changed, then the issue. */
	async issue(values: IssueValues): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		const id = ed.order.id;
		const paid = this.paid;
		const target = this.issueTo;
		const before = { status: ed.order.status_id, issuedAt: ed.order.issued_at };
		await ed.autosave.flush().catch(() => {});
		const patch: OrderPatch = {};
		if (values.work_done !== ed.order.work_done) patch.work_done = values.work_done;
		if (values.master_user_id !== ed.order.master_user_id) {
			patch.master_user_id = values.master_user_id;
		}
		if (values.final_price !== ed.order.final_price) patch.final_price = values.final_price;
		if (values.discount !== ed.order.discount) patch.discount = values.discount;
		if (values.warranty !== ed.order.warranty) patch.warranty = values.warranty;
		if (Object.keys(patch).length > 0) await ed.run((v) => updateOrder(id, v, patch));
		const o = await ed.run((v) => {
			if (paid === null || this.paid !== paid) {
				throw new ApiError(422, 'validation', t.payments.changed, null);
			}
			return issueOrder(id, v, {
				...(target === null ? {} : { status_id: target }),
				...(values.payment === null ? {} : { payment: values.payment, expected_paid: paid })
			});
		});
		void this.#reloadPayments(id);
		this.issueOpen = false;
		// Toasts wait for the dialog to go.
		await tick();
		const clearIssuedAt = before.issuedAt === null && app.can('order_dates_edit');
		undo.push(t.statusChanged(id, app.statusById(o.status_id)?.name ?? ''), () =>
			this.#undoIssue(id, before.status, clearIssuedAt, values.payment)
		);
		// «Печатать акт выдачи»: the order is issued already, a failure to print is only told. Issued from
		// «Принят по гарантии»: the act after warranty.
		if (printSettings.onIssue.act)
			void printDocument(issueKind(app.statusById(before.status)?.name), { orderId: id });
	}

	async #undoIssue(
		id: number,
		statusId: number,
		clearIssuedAt: boolean,
		payment: number | null
	): Promise<void> {
		const ed = this.editor;
		if (ed && ed.order.id === id) {
			const o = await ed.run((v) => changeStatus(id, v, { status_id: statusId }));
			if (clearIssuedAt && o.issued_at !== null) {
				await ed.run((v) => updateOrder(id, v, { issued_at: null }));
			}
		} else {
			await revertIssue(id, { statusId, clearIssuedAt });
		}
		await this.#reloadPayments(id);
		if (payment !== null)
			toast.show({ message: t.payments.stayed(formatMoney(payment)), tone: 'neutral' });
	}

	async returnToWork(statusId: number): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		const id = ed.order.id;
		const issuedStatus = ed.order.status_id;
		await ed.run((v) => changeStatus(id, v, { status_id: statusId }));
		void this.#reloadPayments(id);
		this.returnOpen = false;
		await tick();
		undo.push(t.statusChanged(id, app.statusById(statusId)?.name ?? ''), () =>
			this.#undoStatus(id, issuedStatus)
		);
	}

	/** «Принять» of the warranty case: the status «Принят по гарантии» and a case in the history. */
	async acceptWarranty(c: NewWarrantyCase): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		const id = ed.order.id;
		await ed.run((v) => acceptWarrantyCase(id, v, c));
		void this.#reloadPayments(id);
		this.warrantyOpen = false;
		await tick();
		toast.show({ message: t.warrantyAccepted(id), tone: 'success' });
		// «Печатать акт приёма по гарантии» (the switch of the intake act): the case is saved already.
		if (printSettings.onIntake.act) void printDocument('warranty_intake_act', { orderId: id });
	}

	/**
	 * Prints a document of the order shown, once what is typed is saved: the server prints what it has.
	 * When the save fails (or waits for a conflict to be decided) nothing is printed: a notice says why.
	 */
	async print(kind: DocumentKind): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		if (!(await ed.flush())) {
			toast.show({
				message: ru.print.notPrintedUnsaved(ed.order.id, unsavedReason(ed)),
				tone: 'danger'
			});
			return;
		}
		await printDocument(kind, { orderId: ed.order.id });
	}

	/**
	 * The preview of a document of the order shown, after the save; it can switch to the others. Over a
	 * save that failed it opens all the same, with a notice: it shows the order as saved.
	 */
	async preview(kind: DocumentKind, kinds: readonly DocumentKind[]): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		if (!(await ed.flush())) {
			toast.show({
				message: ru.print.previewUnsaved(ed.order.id, unsavedReason(ed)),
				tone: 'neutral'
			});
		}
		openPreview(kind, { orderId: ed.order.id }, kinds);
	}

	/**
	 * Ctrl/⌘P: the intake act of an order in work, the issue act of an issued one (fields included, not over
	 * a dialog). Call it in an effect, like `issueShortcut`; `when` gives the key to the panel over the card.
	 */
	printShortcut(when: () => boolean = () => true): (() => void) | undefined {
		if (!this.editor) return;
		return printShortcut(() => void this.print(shortcutKind(this.issued)), when);
	}

	/**
	 * «Выдать» on Ctrl/⌘+Enter, fields included, not over a modal (it opens one). Call it in an effect:
	 * it registers while the order can be issued; while `when` says false the key goes to an older
	 * registration (the panel over the card), whichever registered last.
	 */
	issueShortcut(when: () => boolean = () => true): (() => void) | undefined {
		if (!this.editor || this.issued || !this.canEdit) return;
		return registerHotkey('Mod+Enter', () => this.openIssue(), { allowInFields: true, when });
	}
}
