// What the panel and the full card do with their open order (spec 6.2–6.4): the status with «Отменить»,
// «Выдать», «Вернуть в работу», «Принять по гарантии». Every write goes through the order's editor.
import { tick } from 'svelte';
import Trash2 from '@lucide/svelte/icons/trash-2';
import type { DocumentKind } from '$api/DocumentKind';
import type { NewWarrantyCase } from '$api/NewWarrantyCase';
import type { Order } from '$api/Order';
import type { OrderPatch } from '$api/OrderPatch';
import type { Status } from '$api/Status';
import { ApiError, errorMessage } from '#lib/api/client.js';
import {
	acceptWarrantyCase,
	changeStatus,
	deleteOrder,
	getOrder,
	issueOrder,
	updateOrder
} from '#lib/api/orders.js';
import { app } from '#lib/app/context.svelte.js';
import { isConflict } from '#lib/app/entity-editor.svelte.js';
import { undo } from '#lib/app/undo.svelte.js';
import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
import { formatMoney } from '#lib/format/money.js';
import { ru } from '#lib/i18n/ru.js';
import {
	issueKind,
	isIssueAct,
	openPreview,
	printDocument,
	printShortcut,
	shortcutKind
} from '#lib/print/print.svelte.js';
import { printSettings } from '#lib/print/settings.svelte.js';
import type { IntakeCopies } from '#lib/print/intake-copies.js';
import type { MenuItem } from '#lib/ui/DropdownMenu.svelte';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { revertIssue, revertStatus, saveErrorText, type OrderEditor } from './editor.svelte.js';
import { emitOrderChanged } from './events.js';
import type { OrderPartsState } from './parts.svelte.js';
import { paymentsReady, type OrderPaymentsState } from './payments.svelte.js';
import type { IssueValues, RepairValues } from './IssueDialog.svelte';
import { sameValue } from './merge.js';
import { uncertainWrite, writeContext } from './write-context.js';
import { issueWarranty } from './view.js';

const t = ru.order;

/** Только поля, которые меняет диалог выдачи. */
function issuePatch(order: Order, values: RepairValues): OrderPatch {
	const patch: OrderPatch = {};
	if (values.work_done.trim() !== order.work_done.trim()) patch.work_done = values.work_done.trim();
	if (values.master_user_id !== order.master_user_id) patch.master_user_id = values.master_user_id;
	if (values.final_price !== order.final_price) patch.final_price = values.final_price;
	if (!sameValue(values.discount_rule, order.discount_rule))
		patch.discount_rule = values.discount_rule;
	if (!sameValue(values.urgency_rule, order.urgency_rule)) patch.urgency_rule = values.urgency_rule;
	if (values.warranty.trim() !== order.warranty.trim()) patch.warranty = values.warranty.trim();
	return patch;
}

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
	issuedNotice = $state<string | null>(null);
	#issueOrder: Order | null = null;
	/** The issued status picked in the status control; null: the first issued one (`issueOrder`). */
	issueTo = $state<number | null>(null);
	returnOpen = $state(false);
	warrantyOpen = $state(false);
	deleteOpen = $state(false);
	#review = $state.raw<OrderEditor | null>(null);

	get reviewParts(): boolean {
		const editor = this.editor;
		return (
			editor !== null &&
			editor === this.#review &&
			this.status?.kind === 'ready' &&
			!editor.order.deleted_at &&
			this.canEdit &&
			app.can('stock_view')
		);
	}

	finishReview() {
		this.#review = null;
	}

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
		return paymentsReady(p) ? p.paid : null;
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
	get boughtOut(): boolean {
		return this.editor?.order.settlement?.kind === 'buyout';
	}
	get canEdit(): boolean {
		return app.can('orders_edit');
	}
	get canDelete(): boolean {
		return this.editor?.order.deleted_at === null && !this.boughtOut && app.can('orders_delete');
	}

	get deleteMenuItems(): MenuItem[] {
		if (!this.canDelete) return [];
		return [
			{
				label: t.deletion.confirm,
				icon: Trash2,
				danger: true,
				onselect: () => (this.deleteOpen = true)
			}
		];
	}

	/** Подтверждение относится к сохранённой версии и показанным платежам и списаниям. */
	async prepareDelete(parts: OrderPartsState) {
		const ed = this.editor;
		const payments = this.payments;
		const changed = () => new ApiError(409, 'conflict', t.deletion.changed, null);
		if (!ed || !payments || !this.canDelete) throw changed();
		const context = writeContext(() => this.editor === ed && this.deleteOpen && this.canDelete);
		if (!(await ed.flush())) throw new ApiError(422, 'validation', unsavedText(ed), null);
		const { id, version } = ed.order;
		// Платежи и склад меняются независимо от версии заказа. Читаем их и при открытии,
		// и перед отправкой DELETE. При ошибке не подменяем неизвестные суммы и позиции нулями.
		const read = async () => {
			if (!context.active()) throw changed();
			await Promise.all([payments.load(), parts.load()]);
			if (payments.error || parts.error)
				throw new ApiError(0, 'network', payments.error || parts.error!, null);
			if (
				!context.active() ||
				ed.order.version !== version ||
				ed.unsaved ||
				payments.orderVersion !== version ||
				!paymentsReady(payments) ||
				parts.loading ||
				parts.adding ||
				parts.parts.some((p) => parts.isReturning(p.id))
			)
				throw changed();
			return {
				paid: payments.paid,
				prepayment: payments.prepayment,
				payments: payments.payments,
				parts: parts.parts
			};
		};
		const shown = await read();
		return {
			...shown,
			confirm: async () => {
				await ed.run(
					async (v) => {
						if (!sameValue(shown, await read())) throw changed();
						await deleteOrder(id, {
							version: v,
							expected_paid: shown.paid,
							expected_part_ids: shown.parts.map((part) => part.id)
						});
						return ed.order;
					},
					{ expectedVersion: version }
				);
				emitOrderChanged(ed.order, 'deleted');
				if (!context.active()) return false;
				this.deleteOpen = false;
				toast.show({ message: t.deletion.deleted(id) });
				return true;
			}
		};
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
		if (!this.issued || this.boughtOut) return [];
		return [
			{ label: t.returnToWork, disabled: !this.canEdit, onselect: () => (this.returnOpen = true) },
			{ label: t.warrantyCase, disabled: !this.canEdit, onselect: () => (this.warrantyOpen = true) }
		];
	}

	async pickStatus(id: number, previous: number): Promise<void> {
		const ed = this.editor;
		const s = app.statusById(id);
		if (!ed || !s || this.boughtOut) return;
		// An issued status is not set here: «Выдать» checks what is required first (spec 6.4).
		if (s.kind === 'issued') {
			this.openIssue(id);
			return;
		}
		this.#picked = { ed, id };
		try {
			const o = await ed.run((v) => changeStatus(ed.order.id, v, { status_id: id }));
			if (app.statusById(previous)?.kind === 'issued') void this.#reloadPayments(o.id);
			if (ed === this.editor) this.#review = s.kind === 'ready' && previous !== id ? ed : null;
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
			this.finishReview();
		} else {
			await revertStatus(id, statusId);
		}
		if (app.statusById(statusId)?.kind === 'issued') await this.#reloadPayments(id);
	}

	openIssue(statusId: number | null = null): void {
		if (!this.editor || this.issued || !this.canEdit) return;
		const p = this.payments;
		if (p && !p.loading) void p.load();
		this.#issueOrder = this.editor.current;
		this.issuedNotice = null;
		this.issueTo = statusId;
		this.issueOpen = true;
	}

	async #alreadyIssued(id: number, withPayment: boolean, keepDraft = false) {
		void this.#reloadPayments(id);
		this.finishReview();
		const message = this.boughtOut ? t.buyoutConfirmed(id) : t.alreadyIssued(id, withPayment);
		if (keepDraft) {
			this.issuedNotice = message;
			return;
		}
		this.issueOpen = false;
		await tick();
		toast.show({
			message,
			tone: withPayment ? 'danger' : 'neutral'
		});
	}

	/** «Выдать» of the dialog: what was typed goes first, then what the dialog changed, then the issue. */
	async issue(values: IssueValues): Promise<void> {
		const ed = this.editor;
		if (!ed || this.issuedNotice) return;
		const id = ed.order.id;
		const paid = this.paid;
		const context = writeContext(() => this.editor === ed && this.canEdit);
		const target = this.issueTo;
		const shown = this.#issueOrder ?? ed.current;
		if (!(await ed.flush())) {
			throw new ApiError(422, 'validation', unsavedText(ed), null);
		}
		if (!context.active()) throw new ApiError(409, 'conflict', t.issueChanged, null);
		const before = { status: ed.order.status_id, issuedAt: ed.order.issued_at };
		let expectedVersion = shown.version;
		let replayed = false;
		let submitted = false;
		let o: Order;
		try {
			// Пока шло автосохранение, могла прийти новая цена или работа от другого сотрудника.
			if (
				id !== shown.id ||
				before.status !== shown.status_id ||
				Object.keys(issuePatch(ed.order, shown)).length > 0
			) {
				throw new ApiError(409, 'conflict', t.issueChanged, null);
			}
			expectedVersion = ed.order.version;
			// Без ремонта и при выкупе ядро меняет работы и стоимость в одной транзакции с выдачей.
			const patch = values.without_repair || values.buyout ? {} : issuePatch(ed.order, values);
			if (!values.without_repair && !values.buyout && Object.keys(patch).length > 0) {
				const saved = await ed.run((v) => updateOrder(id, v, patch), { expectedVersion });
				// Если коллега уже внёс ту же правку, сервер без 409 возвращает весь новый заказ.
				if (
					saved.status_id !== before.status ||
					Object.keys(issuePatch(saved, values)).length > 0
				) {
					throw new ApiError(409, 'conflict', t.issueChanged, null);
				}
				this.#issueOrder = saved;
				expectedVersion = saved.version;
			}
			o = await ed.run(
				async (v) => {
					if (!context.active()) throw new ApiError(409, 'conflict', t.issueChanged, null);
					if (paid === null || this.paid !== paid) {
						throw new ApiError(422, 'validation', t.payments.changed, null);
					}
					submitted = true;
					const result = await issueOrder(id, v, {
						...(values.without_repair && { without_repair: values.without_repair }),
						...(values.buyout && { buyout: values.buyout }),
						...(values.settlement && { settlement: values.settlement }),
						...(target === null ? {} : { status_id: target }),
						expected_paid: paid,
						...(values.payment === null
							? {}
							: {
									payment: values.payment,
									...(values.payment_method && { payment_method: values.payment_method }),
									...(values.payment_time && { payment_time: values.payment_time })
								})
					});
					replayed = result.replayed;
					return result.order;
				},
				{ expectedVersion }
			);
		} catch (e) {
			if (submitted && uncertainWrite(e) && context.active()) {
				// После обрыва выдачи можно только сверить итог. Заказ мог выдать и другой сотрудник.
				const fresh = await getOrder(id);
				if (!context.active() || fresh.id !== id) throw e;
				ed.receive(fresh);
				await this.#reloadPayments(id);
				if (!context.active() || !this.issued) throw e;
				this.finishReview();
				this.issueOpen = false;
				await tick();
				toast.show({
					message: this.boughtOut ? t.buyoutConfirmed(id) : t.issueConfirmed(id),
					tone: 'neutral'
				});
				return;
			}
			if (!isConflict(e)) throw e;
			if (ed.order.version === expectedVersion) {
				throw new ApiError(0, 'network', t.issueReloadFailed, null);
			}
			this.#issueOrder = ed.order;
			if (this.issued) {
				const initial = { ...shown, warranty: issueWarranty(shown, app.settings.default_warranty) };
				let keepDraft = !!(values.without_repair || values.buyout);
				if (!values.without_repair && !values.buyout) {
					const missing = issuePatch(ed.order, values);
					keepDraft = Object.keys(issuePatch(initial, values)).some((key) => key in missing);
				}
				await this.#alreadyIssued(id, values.payment !== null, keepDraft);
			}
			throw e;
		}
		if (replayed)
			return this.#alreadyIssued(
				id,
				values.payment !== null,
				!!(values.without_repair || values.buyout)
			);
		void this.#reloadPayments(id);
		this.issueOpen = false;
		this.finishReview();
		// Toasts wait for the dialog to go.
		await tick();
		if (values.buyout) {
			toast.show({ message: t.buyoutSaved(id), tone: 'success' });
			return;
		}
		const stampedAt = before.issuedAt === null && app.can('order_dates_edit') ? o.issued_at : null;
		undo.push(t.statusChanged(id, app.statusById(o.status_id)?.name ?? ''), () =>
			this.#undoIssue(id, o.version, before.status, stampedAt, values.payment)
		);
		// Печатаем один раз после подтверждения выдачи. Гарантийный акт выбирается по прежнему статусу.
		if (values.printAct) {
			const kind = issueKind(
				!values.without_repair && app.statusById(before.status)?.warranty_intake
			);
			if (values.copies === undefined) void printDocument(kind, { orderId: id });
			else void printDocument(kind, { orderId: id }, { copies: values.copies });
		}
	}

	async #undoIssue(
		id: number,
		issueVersion: number,
		statusId: number,
		stampedAt: string | null,
		payment: number | null
	): Promise<void> {
		const ed = this.editor;
		if (ed && ed.order.id === id) {
			const o = await ed.run((v) =>
				changeStatus(id, v, { status_id: statusId, undo_issue_version: issueVersion })
			);
			if (stampedAt !== null && o.issued_at === stampedAt) {
				await ed.run((v) => updateOrder(id, v, { issued_at: null }), {
					expectedVersion: o.version
				});
			}
		} else {
			await revertIssue(id, { statusId, issueVersion, stampedAt });
		}
		await this.#reloadPayments(id);
		if (payment !== null)
			toast.show({ message: t.payments.stayed(formatMoney(payment)), tone: 'neutral' });
	}

	async returnToWork(statusId: number): Promise<void> {
		const ed = this.editor;
		if (!ed || this.boughtOut) return;
		const id = ed.order.id;
		const issuedStatus = ed.order.status_id;
		await ed.run((v) => changeStatus(id, v, { status_id: statusId }));
		if (ed === this.editor) this.#review = app.statusById(statusId)?.kind === 'ready' ? ed : null;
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
		if (!ed || this.boughtOut) return;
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
	async print(kind: DocumentKind, intakeCopies?: IntakeCopies): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		if (!(await ed.flush())) {
			toast.show({
				message: ru.print.notPrintedUnsaved(ed.order.id, unsavedReason(ed)),
				tone: 'danger'
			});
			return;
		}
		if (this.boughtOut && isIssueAct(kind)) return;
		await printDocument(kind, { orderId: ed.order.id, intakeCopies });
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
		if (this.boughtOut && isIssueAct(kind)) return;
		openPreview(
			kind,
			{ orderId: ed.order.id },
			this.boughtOut ? kinds.filter((k) => !isIssueAct(k)) : kinds
		);
	}

	/**
	 * Ctrl/⌘P: the intake act of an order in work, the issue act of an issued one (fields included, not over
	 * a dialog). Call it in an effect, like `issueShortcut`; `when` gives the key to the panel over the card.
	 */
	printShortcut(when: () => boolean = () => true): (() => void) | undefined {
		if (!this.editor) return;
		return printShortcut(() => void this.print(shortcutKind(this.issued && !this.boughtOut)), when);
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
