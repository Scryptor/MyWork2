// What the panel and the full card do with their open order (spec 6.2–6.4): the status with «Отменить»,
// «Выдать», «Вернуть в работу», «Принять по гарантии». Every write goes through the order's editor.
import { tick } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import Trash2 from '@lucide/svelte/icons/trash-2';
import type { DocumentKind } from '$api/DocumentKind';
import type { NewWarrantyCase } from '$api/NewWarrantyCase';
import type { Order } from '$api/Order';
import type { OrderPatch } from '$api/OrderPatch';
import type { Status } from '$api/Status';
import { ApiError, errorMessage, errorReason } from '#lib/api/client.js';
import {
	acceptWarrantyCase,
	changeStatus,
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
import { canDeleteOrder, deletionConflict, prepareOrderDelete } from './deletion.js';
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
	readonly #openCreated?: (id: number) => void | Promise<unknown>;
	/** A status picked a moment ago, shown until the server answers. */
	#picked = $state.raw<{ ed: OrderEditor; id: number } | null>(null);
	issueOpen = $state(false);
	issuedNotice = $state<string | null>(null);
	#issueOrder: Order | null = null;
	/** The issued status picked in the status control; null: the first issued one (`issueOrder`). */
	issueTo = $state<number | null>(null);
	#returnFrom = $state.raw<Pick<Order, 'id' | 'version'> | null>(null);
	get returnOpen(): boolean {
		return this.#returnFrom !== null;
	}
	set returnOpen(open: boolean) {
		const order = this.editor?.order;
		this.#returnFrom = open && order ? { id: order.id, version: order.version } : null;
	}
	warrantyOpen = $state(false);
	deleteOpen = $state(false);
	#review = $state.raw<OrderEditor | null>(null);

	get reviewParts(): boolean {
		const editor = this.editor;
		return (
			editor !== null &&
			editor === this.#review &&
			this.status?.kind === 'ready' &&
			this.canEdit &&
			app.can('stock_view')
		);
	}

	finishReview() {
		this.#review = null;
	}

	/** `editor`: the editor of the order shown now, read at every action and every «Отменить». */
	constructor(
		editor: () => OrderEditor | null,
		payments?: () => OrderPaymentsState | null,
		openCreated?: (id: number) => void | Promise<unknown>
	) {
		this.#openCreated = openCreated;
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
		return app.can('orders_edit') && !this.editor?.order.deleted_at;
	}
	get canAcceptWarranty(): boolean {
		return this.issued && !this.boughtOut && this.canEdit && app.can('orders_create');
	}
	get pendingWarranty(): boolean {
		return this.editor?.order.device?.warranty_state === 'pending';
	}
	get canDelete(): boolean {
		return !!this.editor && canDeleteOrder(this.editor.order);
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
		if (!ed || !payments || !this.canDelete) throw deletionConflict();
		const context = writeContext(() => this.editor === ed && this.deleteOpen && this.canDelete);
		if (!(await ed.flush())) throw new ApiError(422, 'validation', unsavedText(ed), null);
		const { id, version } = ed.order;
		const read = async () => {
			await Promise.all([payments.load(), parts.load()]);
			if (payments.error || parts.error)
				throw new ApiError(0, 'network', payments.error || parts.error!, null);
			if (
				!paymentsReady(payments) ||
				parts.loading ||
				parts.adding ||
				parts.parts.some((p) => parts.isReturning(p.id))
			)
				throw deletionConflict();
			return {
				orderVersion: payments.orderVersion,
				paid: payments.paid,
				prepayment: payments.prepayment,
				payments: payments.payments,
				parts: parts.parts
			};
		};
		const shown = await prepareOrderDelete(
			ed.order,
			read,
			() => context.active() && ed.order.version === version && !ed.unsaved
		);
		return {
			rows: new SvelteMap([[id, shown]]),
			confirm: async () => {
				await ed.run(
					async () => {
						await shown.confirm();
						return ed.order;
					},
					{ expectedVersion: version }
				);
				emitOrderChanged(ed.order, 'deleted');
				if (!context.active()) return false;
				toast.show({ message: t.deletion.deleted(id) });
				return true;
			}
		};
	}
	/** Statuses of the status control: not archived, and the order's own. */
	get pickable(): Status[] {
		const own = this.editor?.order.status_id;
		return app.statuses.filter(
			(s) =>
				s.id === own ||
				(!s.archived && (!s.warranty_intake || !!this.editor?.order.device?.warranty_state))
		);
	}
	/** Statuses «Вернуть в работу» offers: not issued, not archived. */
	get backToWork(): Status[] {
		return app.statuses.filter(
			(s) =>
				!s.archived &&
				s.kind !== 'issued' &&
				(!s.warranty_intake || !!this.editor?.order.device?.warranty_state)
		);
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
			...(this.canAcceptWarranty
				? [{ label: t.warrantyCase, onselect: () => (this.warrantyOpen = true) }]
				: [])
		];
	}

	async pickStatus(
		id: number,
		previous: number,
		menu?: { expectedVersion: number; active: () => boolean }
	): Promise<void> {
		const ed = this.editor;
		const s = app.statusById(id);
		if (!ed || !s || this.boughtOut || (menu && !menu.active())) return;
		// An issued status is not set here: «Выдать» checks what is required first (spec 6.4).
		if (s.kind === 'issued') {
			this.openIssue(id);
			return;
		}
		const shown = ed.order.status_id;
		this.#picked = { ed, id };
		try {
			const o = await ed.run((v) => {
				// В карточке возможны два быстрых выбора. Команда из строки относится
				// только к тому открытию и той версии, которые видел сотрудник.
				const current = ed.order.status_id;
				if (
					(menu && (!menu.active() || ed.order.version !== v)) ||
					(current !== shown && current !== previous && current !== id)
				)
					throw new ApiError(422, 'validation', t.statusMoved, null);
				return changeStatus(ed.order.id, v, { status_id: id });
			}, menu);
			if (app.statusById(previous)?.kind === 'issued') void this.#reloadPayments(o.id);
			if (ed === this.editor) this.#review = s.kind === 'ready' && previous !== id ? ed : null;
			undo.push(t.statusChanged(o.id, s.name), () => this.#undoStatus(o.id, previous));
		} catch (e) {
			if (!menu || menu.active())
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
		if (this.pendingWarranty) {
			toast.show({
				message: 'Сначала укажите решение по гарантии и заключение мастера',
				tone: 'neutral'
			});
			return;
		}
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
		const clause =
			!values.buyout && shown.client_part_info && !shown.client_part_info.pending
				? ed.partWarranty.text
				: null;
		if (!(await ed.flush())) {
			throw new ApiError(422, 'validation', unsavedText(ed), null);
		}
		if (!context.active()) throw new ApiError(409, 'conflict', t.issueChanged, null);
		if (clause !== null) {
			const fresh = await ed.partWarranty.refresh();
			if (!context.active()) throw new ApiError(409, 'conflict', t.issueChanged, null);
			if (fresh !== clause) throw new ApiError(422, 'validation', t.partWarrantyChanged, null);
		}
		const before = { status: ed.order.status_id, issuedAt: ed.order.issued_at };
		let expectedVersion = shown.version;
		let replayed = false;
		let submitted = false;
		let o: Order;
		try {
			// Пока шло автосохранение, могли измениться цена, работы или условия гарантии.
			if (
				id !== shown.id ||
				before.status !== shown.status_id ||
				!sameValue(ed.order.client_part_info, shown.client_part_info) ||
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
					!sameValue(saved.client_part_info, shown.client_part_info) ||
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
									...(values.payment_point_id !== undefined && {
										payment_point_id: values.payment_point_id
									}),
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
		// У старых гарантийных приёмов до обновления сохранился только статус.
		if (values.printAct) {
			const result = shown.device?.warranty_state;
			const kind = issueKind(
				!values.without_repair &&
					(result
						? result === 'covered' || result === 'extras'
						: app.statusById(before.status)?.warranty_intake)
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
		let dateError: unknown = null;
		if (ed && ed.order.id === id) {
			const o = await ed.run((v) =>
				changeStatus(id, v, { status_id: statusId, undo_issue_version: issueVersion })
			);
			if (stampedAt !== null && o.issued_at === stampedAt) {
				try {
					await ed.run((v) => updateOrder(id, v, { issued_at: null }), {
						expectedVersion: o.version
					});
				} catch (e) {
					dateError = e;
				}
			}
		} else {
			({ dateError } = await revertIssue(id, { statusId, issueVersion, stampedAt }));
		}
		await this.#reloadPayments(id);
		if (payment !== null)
			toast.show({ message: t.payments.stayed(formatMoney(payment)), tone: 'neutral' });
		if (dateError !== null) {
			toast.show({
				message: ru.bulk.dateFailed('№ ' + id, errorReason(dateError)),
				tone: 'danger'
			});
		}
	}

	async returnToWork(statusId: number): Promise<void> {
		const ed = this.editor;
		if (!ed || this.boughtOut) return;
		const shown = this.#returnFrom ?? ed.order;
		if (!this.issued || ed.order.id !== shown.id || ed.order.version !== shown.version)
			throw new ApiError(409, 'conflict', t.statusMoved, null);
		const id = ed.order.id;
		const issuedStatus = ed.order.status_id;
		await ed.run((v) => changeStatus(id, v, { status_id: statusId }), {
			expectedVersion: shown.version
		});
		if (ed === this.editor) this.#review = app.statusById(statusId)?.kind === 'ready' ? ed : null;
		void this.#reloadPayments(id);
		this.returnOpen = false;
		await tick();
		undo.push(t.statusChanged(id, app.statusById(statusId)?.name ?? ''), () =>
			this.#undoStatus(id, issuedStatus)
		);
	}

	/** Сервер возвращает другой заказ. Редактор и платежи прежней выдачи остаются у исходной карточки. */
	async acceptWarranty(c: NewWarrantyCase, expectedVersion?: number): Promise<void> {
		const ed = this.editor;
		if (!ed || !this.canAcceptWarranty)
			throw new ApiError(403, 'forbidden', 'Нет права на повторный приём', null);
		const context = writeContext(() => this.editor === ed && this.canAcceptWarranty);
		if (!(await ed.flush())) throw new ApiError(422, 'validation', unsavedText(ed), null);
		if (
			!context.active() ||
			(expectedVersion !== undefined && expectedVersion !== ed.order.version)
		)
			throw new ApiError(
				409,
				'conflict',
				'Заказ изменился. Откройте приём ещё раз и сверьте данные',
				null
			);
		const { id, version } = ed.order;
		const created = await acceptWarrantyCase(id, version, c);
		if (!context.active()) return;
		// Даже при ответе 2xx соединение может оборваться до получения JSON.
		// До подтверждения номера оставляем форму и прежний ключ повтора.
		if (
			!Number.isSafeInteger(created?.id) ||
			created.id <= 0 ||
			created.id === id ||
			!created.device?.warranty_state ||
			created.device.related_order_id !== id
		)
			throw new ApiError(0, 'network', 'Не удалось получить номер гарантийного заказа', null);
		this.warrantyOpen = false;
		emitOrderChanged(created, 'created');
		const print = printSettings.onIntake.act;
		// После перехода активен уже новый редактор. Сеанс всё ещё должен быть прежним.
		const session = writeContext(() => true);
		await tick();
		if (!session.active()) return;
		try {
			await this.#openCreated?.(created.id);
			if (session.active())
				toast.show({ message: t.warrantyAccepted(created.id), tone: 'success' });
		} catch {
			if (session.active())
				toast.show({
					message: `Заказ № ${created.id} принят. Не удалось открыть его автоматически.`,
					tone: 'danger'
				});
		}
		if (print && session.active())
			void printDocument('warranty_intake_act', { orderId: created.id });
	}

	/**
	 * Prints a document of the order shown, once what is typed is saved: the server prints what it has.
	 * When the save fails (or waits for a conflict to be decided) nothing is printed: a notice says why.
	 */
	async print(
		kind: DocumentKind,
		intakeCopies?: IntakeCopies,
		active?: () => boolean
	): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		const saved = await ed.flush();
		if (active && !active()) return;
		if (!saved) {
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
	async preview(
		kind: DocumentKind,
		kinds: readonly DocumentKind[],
		checklist?: 'intake' | 'outgoing',
		active?: () => boolean
	): Promise<void> {
		const ed = this.editor;
		if (!ed) return;
		const saved = await ed.flush();
		if (active && !active()) return;
		if (!saved) {
			toast.show({
				message: ru.print.previewUnsaved(ed.order.id, unsavedReason(ed)),
				tone: 'neutral'
			});
		}
		if (this.boughtOut && isIssueAct(kind)) return;
		if (checklist) {
			openPreview(kind, { orderId: ed.order.id, checklist }, kinds, 1);
			return;
		}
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
		return printShortcut(() => {
			const state = this.editor?.order.device?.warranty_state;
			const kind = state
				? this.issued
					? issueKind(state === 'covered' || state === 'extras')
					: 'warranty_intake_act'
				: shortcutKind(this.issued && !this.boughtOut);
			void this.print(kind);
		}, when);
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
