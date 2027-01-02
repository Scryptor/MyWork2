<!-- The fields of an order (spec 6.2), shared by the panel and the full card: text is saved a moment after
     the last key or on leaving the field, choices and switches at once. A conflict with another computer
     marks the disputed fields with «Оставить моё» / «Взять новое». -->
<script lang="ts">
	import { display } from '#lib/design/prefs.svelte.js';
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import ArrowUpRight from '@lucide/svelte/icons/arrow-up-right';
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Eye from '@lucide/svelte/icons/eye';
	import EyeOff from '@lucide/svelte/icons/eye-off';
	import KeyRound from '@lucide/svelte/icons/key-round';
	import ListPlus from '@lucide/svelte/icons/list-plus';
	import Monitor from '@lucide/svelte/icons/monitor';
	import NotebookPen from '@lucide/svelte/icons/notebook-pen';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import UserRound from '@lucide/svelte/icons/user-round';
	import Wrench from '@lucide/svelte/icons/wrench';
	import { tick, untrack, type Snippet } from 'svelte';
	import { resolve } from '$app/paths';
	import type { Client } from '$api/Client';
	import type { Order } from '$api/Order';
	import type { SerialKind } from '$api/SerialKind';
	import SerialField from '#lib/devices/SerialField.svelte';
	import type { StockRack } from '$api/StockRack';
	import type { StockCellRef } from '$api/StockCellRef';
	import { listStockRacks } from '#lib/api/stock.js';
	import { cellOptions, sameCell } from '#lib/stock/places.js';
	import { app } from '#lib/app/context.svelte.js';
	import { clientHref } from '#lib/clients/view.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import {
		countLabel,
		displayName,
		formatMoney,
		formatPhone,
		dialNumber,
		normalizeSearch
	} from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { createWorkSuggestions } from './frequent-works.svelte.js';
	import { splitWorks } from './works.js';
	import { joinChips, splitChips } from '#lib/intake/draft.js';
	import MultiCombobox from '#lib/ui/MultiCombobox.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import FieldDispute from '#lib/ui/FieldDispute.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import AdjustmentInput from '#lib/ui/AdjustmentInput.svelte';
	import { adjustmentText } from '#lib/format/money.js';
	import type { PriceAdjustment } from '$api/PriceAdjustment';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import PatternField from '#lib/ui/PatternField.svelte';
	import Popover from '#lib/ui/Popover.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { Autosave } from './autosave.js';
	import type { Conflict, OrderField, OrderValues } from './editor.svelte.js';
	import {
		orderMasterChoices,
		masterName,
		masterOf,
		masterValue,
		type MasterList
	} from './masters.js';
	import { orderCost } from './parts.svelte.js';
	import OrderPayments from './OrderPayments.svelte';
	import WorkFolder from './WorkFolder.svelte';
	import type { OrderPaymentsState, ResolveSettlement } from './payments.svelte.js';
	import { patternText } from './pattern.js';
	import { formatDate } from '#lib/format/date.js';
	import WarrantyDecision from './WarrantyDecision.svelte';
	import type { WarrantyCases } from './warranty-cases.svelte.js';
	import { estimateText, isNoWarranty, orderTotal } from './view.js';

	import type { OrderEditor } from './editor.svelte.js';
	import { deviceWindow } from '#lib/devices/history.svelte.js';
	import History from '@lucide/svelte/icons/history';
	let {
		editor,
		order,
		autosave,
		onresolve,
		payments,
		client,
		dictionaries,
		readonly = false,
		editDevice = false,
		columns = 0,
		extraWarranty,
		extraPhotos,
		idPrefix = 'order',
		partsTotal = 0,
		conflicts = new Map(),
		flashed = new Set(),
		onkeep,
		ontake,
		onflashend,
		onopenclient,
		comments,
		checklist,
		warrantyCases,
		onwarranty
	}: {
		order: Order;
		editor?: OrderEditor;
		autosave: Autosave<OrderValues>;
		payments: OrderPaymentsState | null;
		onresolve?: ResolveSettlement;
		client: Client | null;
		dictionaries: {
			/** The masters: users marked «Мастер»; `null` until read, `'failed'` when not read. */
			masters: MasterList;
			warranty: string[];
			work_done: string[];
			device_type?: string[];
			brand?: string[];
			color?: string[];
			completeness?: string[];
			condition?: string[];
		};
		/** No editing (no right to edit orders). An issued order keeps its fields editable. */
		readonly?: boolean;
		/** The device as fields (the full card), not as a line of text (the panel). */
		editDevice?: boolean;
		columns?: 0 | 1 | 2 | 3;
		extraWarranty?: Snippet;
		extraPhotos?: Snippet;
		/** Field ids are `<idPrefix>-<field>`: the same field gets focus back on another order. */
		idPrefix?: string;
		/** The parts written off from the stock into the order, in kopecks: the cost line under «Расходы». */
		partsTotal?: number;
		conflicts?: ReadonlyMap<OrderField, Conflict>;
		flashed?: ReadonlySet<OrderField>;
		onkeep?: (field: OrderField) => void;
		ontake?: (field: OrderField) => void;
		onflashend?: (field: OrderField) => void;
		/** «открыть» at the client: the panel closes before «Клиенты» opens; without it a plain link. */
		onopenclient?: (e: MouseEvent) => void;
		/** Записи мастеров идут рядом с внутренней заметкой. */
		comments?: Snippet;
		checklist?: Snippet;
		warrantyCases: WarrantyCases;
		onwarranty: (e: MouseEvent) => void;
	} = $props();

	// «открыть»: the client's panel on «Клиенты», for those who may see the list.
	const canOpenClient = $derived(app.can('clients_view') || app.can('orders_create'));

	const t = ru.order;
	const panel = $derived(columns > 0 || !editDevice);
	const compactDevice = $derived(!editDevice || columns === 1);
	const padding = $derived(panel || display.phone ? 'sm' : 'md');
	const LABELS: Partial<Record<OrderField, string>> = {
		partner_order_number: t.partnerNumber,
		device_type: t.deviceType,
		brand: t.brand,
		model: t.model,
		color: t.color,
		serial: t.serial,
		serial_kind: ru.devices.serialKind,
		device_password: t.devicePassword,
		device_pattern: t.devicePattern,
		completeness: t.completeness,
		device_condition: t.condition,
		malfunction: t.malfunction,
		work_done: t.workDone,
		master_user_id: t.master,
		service_point_id: t.point,
		pickup_point_id: t.pickup,
		storage_cell: t.storage,
		final_price: t.finalPrice,
		discount_rule: t.discount,
		urgency_rule: t.urgency,
		extra_costs: t.extraCosts,
		warranty: t.warrantyTerm,
		need_call: ru.flags.needCall,
		need_parts: ru.flags.needParts,
		internal_comment: t.comment
	};
	/** The device's fields, in their order on screen. */
	const DEVICE = [
		'device_type',
		'brand',
		'model',
		'color',
		'serial',
		'device_password',
		'device_pattern'
	] as const satisfies readonly OrderField[];
	/** What came with the device and how it looks: text of any length. */
	const DEVICE_NOTES = [
		'completeness',
		'device_condition'
	] as const satisfies readonly OrderField[];
	const DEVICE_ALL: OrderField[] = [...DEVICE, 'serial_kind', ...DEVICE_NOTES];
	type NoteField = (typeof DEVICE_NOTES)[number];
	let notes = $state<Partial<Record<NoteField, ReturnType<typeof MultiCombobox>>>>({});

	let moneySection = $state<ReturnType<typeof OrderPayments> | null>(null);
	export function openPayment(asPrepayment: boolean) {
		moneySection?.openPayment(asPrepayment);
	}
	export function commitDeviceNotes() {
		for (const f of DEVICE_NOTES) notes[f]?.commitPending();
	}

	const idOf = (f: OrderField) => `${idPrefix}-${f}`;
	/** «Что это?» of the fields whose meaning the label does not tell. */
	const HELP: Partial<Record<OrderField, readonly string[]>> = {
		final_price: ru.help.order.finalPrice,
		extra_costs: ru.help.order.extraCosts,
		need_call: ru.help.order.needCall,
		need_parts: ru.help.order.needParts
	};

	/** Device fields chosen from a dictionary; the others are typed. */
	type DeviceChoice = 'device_type' | 'brand' | 'color';
	const DEVICE_CHOICES: DeviceChoice[] = ['device_type', 'brand', 'color'];
	const isChoice = (f: OrderField): f is DeviceChoice => DEVICE_CHOICES.includes(f as DeviceChoice);
	const choiceItems = $derived(
		Object.fromEntries(
			DEVICE_CHOICES.map((f) => [f, (dictionaries[f] ?? []).map((value) => ({ value }))])
		) as Record<DeviceChoice, { value: string }[]>
	);
	const canAssignMaster = $derived(app.can('order_master_assign'));
	const masterOptions = $derived(
		orderMasterChoices(dictionaries.masters, canAssignMaster, app.me.user_id, order)
	);
	// Отметку «Мастер» могли снять после открытия карточки. Отклонённое назначение
	// нельзя исправить выбором другого мастера, а остальные правки можно сохранить.
	$effect(() => {
		if (canAssignMaster || autosave.error?.code !== 'validation') return;
		const rejected = autosave.error.body?.fields.find((f) => f.field === 'master_user_id');
		if (!rejected || autosave.pending.master_user_id === undefined) return;
		untrack(() => {
			autosave.discard('master_user_id');
			autosave.retry();
			toast.show({ message: rejected.message, tone: 'danger' });
		});
	});
	const freeWarranty = $derived(order.device?.warranty_state === 'covered');
	const warrantyItems = $derived(dictionaries.warranty.map((value) => ({ value })));

	/** «Без точки» in the select of points: selects take numbers, an order takes `null` (ids start at 1). */
	const NO_POINT = 0;
	const pointLabel = (id: number) => app.points.find((p) => p.id === id)?.name ?? t.pointNumber(id);
	/** «Без точки» and the points not in the archive; the order's own archived point stays, not choosable. */
	const pointOptions = $derived.by(() => {
		const items: { value: number; label: string; disabled?: boolean }[] = [
			{ value: NO_POINT, label: t.noPoint },
			...app.activePoints.map((p) => ({ value: p.id, label: p.name }))
		];
		const current = order.service_point_id;
		if (current !== null && !items.some((i) => i.value === current)) {
			const known = app.points.find((p) => p.id === current);
			const label = known ? t.pointArchived(known.name) : t.pointNumber(current);
			items.push({ value: current, label, disabled: true });
		}
		return items;
	});

	/** What the field shows: own unsaved value, or the order's. */
	const shown = <K extends OrderField>(f: K): OrderValues[K] => autosave.value(f, order[f]);

	// У пустого номера нет сохранённого типа. Оставляем выбор в форме для следующего ввода.
	let emptyChoice = $state<{ orderId: number; kind: SerialKind | null } | null>(null);
	const serialKind = $derived(
		!shown('serial').trim() && emptyChoice?.orderId === order.id
			? emptyChoice.kind
			: (shown('serial_kind') ?? null)
	);
	function chooseKind(kind: SerialKind | null) {
		if (shown('serial').trim()) autosave.commit('serial_kind', kind);
		else emptyChoice = { orderId: order.id, kind };
	}
	function editSerial(value: string) {
		if (app.serialKindSupported) {
			if (!value.trim()) {
				emptyChoice = { orderId: order.id, kind: serialKind };
				if (shown('serial_kind')) autosave.edit('serial_kind', null);
			} else if (!shown('serial').trim() && emptyChoice?.orderId === order.id) {
				if (emptyChoice.kind) autosave.edit('serial_kind', emptyChoice.kind);
				emptyChoice = null;
			}
		}
		autosave.edit('serial', value);
	}

	const canEditPartner = $derived(
		!readonly && !order.deleted_at && app.settings.show_partner_order_number !== false
	);
	const partnerNumber = $derived(shown('partner_order_number') ?? '');
	let partnerEditing = $state<number | null>(null);
	let partnerInput = $state<HTMLInputElement | null>(null);

	async function editPartner() {
		partnerEditing = order.id;
		await tick();
		partnerInput?.focus();
	}

	function finishPartner() {
		partnerEditing = null;
		autosave.release();
		void autosave.flush().catch(() => {});
	}
	const editorWithReceivedPart = $derived.by(() => {
		const part = shown('client_part_info');
		return part && !part.pending ? editor : null;
	});
	$effect(() => {
		// При сбое оставляем текст, загруженный при входе. Перед выдачей обязательно сверяем его снова.
		if (editorWithReceivedPart) void editorWithReceivedPart.partWarranty.refresh().catch(() => {});
	});
	let worksOpen = $state(false);
	let workQuery = $state('');
	const workSuggestions = createWorkSuggestions({
		open: () => worksOpen,
		orderId: () => order.id,
		deviceType: () => shown('device_type'),
		items: () => dictionaries.work_done,
		query: () => workQuery
	});
	const addedWorks = $derived(
		new Set(splitWorks(shown('work_done'), dictionaries.work_done).map(normalizeSearch))
	);
	function showWorks(open: boolean) {
		if (open) workQuery = '';
		worksOpen = open;
	}
	function addWork(work: string) {
		if (readonly || addedWorks.has(normalizeSearch(work))) return;
		const current = shown('work_done').trimEnd();
		autosave.commit('work_done', current ? current + '\n' + work : work);
	}

	// У загружаемого списка тоже есть недоступный пункт. Пометка нужна только после загрузки.
	const inactiveMaster = $derived.by(() => {
		const id = shown('master_user_id');
		if (!panel || id === null || !Array.isArray(dictionaries.masters)) return;
		if (masterOptions.items.some((item) => item.value === id && item.disabled))
			return masterName(dictionaries.masters, id, order.master);
	});

	const statusKind = $derived(app.statusById(order.status_id)?.kind);
	const pickupOptions = $derived.by(() => {
		const intake = shown('service_point_id');
		const options = pointOptions.filter((p) => p.value !== NO_POINT && !p.disabled);
		options.unshift({
			value: NO_POINT,
			label: intake ? `${t.atIntake} · ${pointLabel(intake)}` : t.atIntake
		});
		const picked = order.pickup_point_id;
		if (picked != null && !options.some((p) => p.value === picked))
			options.push({ value: picked, label: t.pointArchived(pointLabel(picked)), disabled: true });
		return options;
	});

	let racks = $state.raw<StockRack[]>([]);
	let rackFailure = $state(false);
	let reload = $state(0);
	const buyout = $derived(order.settlement?.kind === 'buyout');
	const mayStore = $derived(
		app.can('stock_view') &&
			!order.deleted_at &&
			(statusKind !== 'issued' || (buyout && !!order.storage_cell))
	);
	$effect(() => {
		if (!mayStore) return;
		void reload;
		let active = true;
		rackFailure = false;
		listStockRacks({}).then(
			(result) => {
				if (active) racks = result;
			},
			() => {
				if (active) rackFailure = true;
			}
		);
		return () => {
			active = false;
		};
	});
	const cells = $derived(cellOptions(racks));
	const storageOptions = $derived.by(() => {
		const labels = new Map(
			racks.map((r) => [
				r.id,
				[r.label, r.service_point_id === null ? '' : pointLabel(r.service_point_id)]
					.filter(Boolean)
					.join(' · ')
			])
		);
		return [
			{ value: '-', label: t.unplaced },
			...cells.map((c) => {
				const name = labels.get(c.ref.rack_id);
				return { value: c.value, label: name ? `${c.value} · ${name}` : c.value };
			})
		];
	});
	const codeOf = (at: StockCellRef | null) =>
		at ? cells.find((c) => sameCell(at, c.ref))?.value : null;

	// Money: an amount goes as it is typed; while the text is not an amount nothing is sent and the field
	// keeps the last amount it wrote, so leaving it shows the error instead of the old sum.
	type MoneyField = 'final_price' | 'extra_costs';
	const MONEY: MoneyField[] = ['final_price', 'extra_costs'];
	const fields = ['final_price', 'discount_rule', 'urgency_rule', 'extra_costs'] as const;
	let invalid = $state({
		final_price: false,
		discount_rule: false,
		urgency_rule: false,
		extra_costs: false
	});
	const held: Partial<Record<MoneyField, number | null>> = {};
	function money(f: MoneyField): number | null {
		return invalid[f] && f in held ? (held[f] ?? null) : shown(f);
	}
	function setMoney(f: MoneyField, v: number | null) {
		held[f] = v;
		if (f === 'final_price') autosave.edit(f, v);
		else autosave.edit(f, v ?? 0);
	}
	$effect(() => {
		for (const f of MONEY) if (invalid[f]) untrack(() => autosave.discard(f));
	});

	const estimate = $derived(estimateText(order));
	const total = $derived(
		invalid.final_price || invalid.discount_rule || invalid.urgency_rule
			? null
			: orderTotal({
					final_price: shown('final_price'),
					discount_rule: shown('discount_rule'),
					urgency_rule: shown('urgency_rule')
				})
	);

	/** The password and the pattern key are shown (one button for both). */
	let revealed = $state(false);
	let deviceOpen = $state(false);
	function showDevice(open: boolean) {
		deviceOpen = open;
		if (!open) revealed = false;
	}
	let passwordOpen = $state(false);
	let passwordDraft = $state('');
	let patternDraft = $state('');

	function editPassword() {
		revealed = false;
		passwordDraft = shown('device_password');
		patternDraft = shown('device_pattern');
		passwordOpen = true;
	}

	function savePassword() {
		passwordOpen = false;
		if (readonly) return;
		const passwordChanged = passwordDraft !== shown('device_password');
		const patternChanged = patternDraft !== shown('device_pattern');
		if (passwordChanged) autosave.edit('device_password', passwordDraft);
		if (patternChanged) autosave.edit('device_pattern', patternDraft);
		if (passwordChanged || patternChanged) void autosave.flush().catch(() => {});
	}

	$effect(() => {
		if (passwordOpen && !readonly) return submitShortcut(savePassword);
	});

	const revealLabel = $derived.by(() => {
		if (order.device_password && order.device_pattern)
			return revealed ? t.hideSecrets : t.showSecrets;
		if (order.device_pattern) return revealed ? t.hidePattern : t.showPattern;
		return revealed ? ru.fields.hidePassword : ru.fields.showPassword;
	});
	let allPhones = $state(false);
	const phones = $derived(client?.phones ?? []);
	const mainPhone = $derived(phones[0]);
	const otherPhones = $derived(phones.slice(1));
	const deviceLine = $derived(
		[order.device_type, order.brand, order.model, order.color].filter(Boolean).join(' · ')
	);

	/**
	 * Leaving a field saves what was typed in it; then it shows the text as the server keeps it. Another
	 * window taking focus (Alt-Tab) is not leaving: the field gets focus back with the text as typed.
	 */
	function leave(e: FocusEvent) {
		void autosave.flush().catch(() => {});
		if (e.relatedTarget === null || !document.hasFocus()) return;
		autosave.release();
	}

	const flash = (fields: readonly OrderField[]) => fields.some((f) => flashed.has(f));
	function endFlash(fields: readonly OrderField[]) {
		for (const f of fields) onflashend?.(f);
	}

	function secretField(f: OrderField): boolean {
		return f === 'device_password' || (f === 'device_pattern' && compactDevice);
	}

	function resolveDispute(f: OrderField, choose?: (field: OrderField) => void) {
		if (secretField(f)) revealed = false;
		if ((f === 'serial' || f === 'serial_kind') && choose === ontake) emptyChoice = null;
		choose?.(f);
	}

	function asText(f: OrderField, v: unknown): string {
		if (f === 'serial' && app.serialKindSupported) {
			if (!order.serial) return ru.devices.noSerial;
			const kind = order.serial_kind
				? ru.devices.serialKinds[order.serial_kind]
				: ru.devices.autoSerial;
			return `${kind} · ${order.serial}`;
		}
		if (f === 'pickup_point_id') return typeof v === 'number' ? pointLabel(v) : t.atIntake;
		if (f === 'storage_cell' && v) {
			const at = v as StockCellRef;
			return codeOf(at) ?? t.cellNumber(at.rack_id, at.shelf, at.cell);
		}
		if (f === 'service_point_id') return typeof v === 'number' ? pointLabel(v) : t.noPoint;
		if (typeof v === 'boolean') return v ? t.yes : t.no;
		if (v === null || v === '') return t.empty;
		if (!revealed && secretField(f)) return '••••';
		if (f === 'master_user_id' && typeof v === 'number') {
			return masterName(dictionaries.masters, v, String(v));
		}
		if (f === 'discount_rule' || f === 'urgency_rule') return adjustmentText(v as PriceAdjustment);
		if (MONEY.includes(f as MoneyField) && typeof v === 'number') return formatMoney(v);
		if (f === 'device_pattern' && typeof v === 'string') return patternText(v);
		return String(v);
	}
</script>

{#snippet dispute(f: OrderField)}
	{@const field = f === 'serial' && !conflicts.has(f) ? 'serial_kind' : f}
	{@const c = conflicts.get(field)}
	{#if c}
		<FieldDispute
			label={LABELS[f] ?? f}
			theirs={asText(f, c.theirs)}
			onkeep={f === 'master_user_id' && masterOptions.disabled
				? undefined
				: () => resolveDispute(field, onkeep)}
			ontake={() => resolveDispute(field, ontake)}
		>
			{#snippet actions()}
				{#if secretField(f) && c.theirs}
					<Button size="sm" onclick={() => (revealed = !revealed)}>
						{#if f === 'device_pattern'}
							{revealed ? t.hidePattern : t.showPattern}
						{:else}
							{revealed ? ru.fields.hidePassword : ru.fields.showPassword}
						{/if}
					</Button>
				{/if}
			{/snippet}
		</FieldDispute>
	{/if}
{/snippet}

{#snippet clientActions()}
	{#if app.can('clients_view')}
		{#key order.client_id}
			<WorkFolder kind="client" id={order.client_id} {order} {client} small />
		{/key}
	{/if}
	{#if canOpenClient}
		<a class="open-client" href={resolve(clientHref(order.client_id))} onclick={onopenclient}
			>{ru.client.open}<ArrowUpRight size={14} aria-hidden="true" /></a
		>
	{/if}
{/snippet}

{#snippet clientLines()}
	{#if client}
		<p class="line">
			<span class="strong">{displayName(client.full_name)}</span>
			{#if client.blacklisted}<Badge tone="danger">{ru.flags.blacklisted}</Badge>{/if}
		</p>
		{#if mainPhone}
			<p class="line num">
				<a href="tel:{dialNumber(mainPhone.phone, mainPhone.country)}"
					>{formatPhone(mainPhone.phone, mainPhone.country)}</a
				>
				{#if mainPhone.note}<span class="muted">{mainPhone.note}</span>{/if}
				{#if otherPhones.length > 0 && !allPhones}
					<button type="button" class="link" onclick={() => (allPhones = true)}>
						{t.morePhones}
						{countLabel(otherPhones.length, t.phoneForms)}
					</button>
				{/if}
			</p>
		{/if}
		{#if allPhones}
			{#each otherPhones as p, i (i)}
				<p class="line num">
					<a href="tel:{dialNumber(p.phone, p.country)}">{formatPhone(p.phone, p.country)}</a>
					{#if p.note}<span class="muted">{p.note}</span>{/if}
				</p>
			{/each}
		{/if}
	{:else}
		<p class="line muted">{t.clientNumber(order.client_id)}</p>
	{/if}
	{#if canEditPartner || partnerNumber || conflicts.has('partner_order_number')}
		<div
			class="flashable partner"
			class:flash={flash(['partner_order_number'])}
			onanimationend={() => endFlash(['partner_order_number'])}
		>
			{#if canEditPartner && partnerEditing === order.id}
				<TextInput
					label={t.partnerNumber}
					hint={t.partnerHint}
					placeholder={t.partnerPlaceholder}
					autocomplete="off"
					bind:ref={partnerInput}
					bind:value={
						() => partnerNumber, (v) => autosave.edit('partner_order_number', v.trim() ? v : null)
					}
					onblur={leave}
					onenter={finishPartner}
				>
					{#snippet suffix()}
						<IconButton
							size="sm"
							label={t.finishPartnerNumber}
							icon={Check}
							onclick={finishPartner}
						/>
					{/snippet}
				</TextInput>
			{:else if partnerNumber}
				<div class="line">
					<span class="partner-text">{t.partnerOrder(partnerNumber.trim())}</span>
					{#if canEditPartner}
						<IconButton size="sm" label={t.editPartnerNumber} icon={Pencil} onclick={editPartner} />
					{/if}
				</div>
			{:else if canEditPartner}
				<Button size="sm" variant="ghost" icon={Plus} onclick={editPartner}
					>{t.addPartnerNumber}</Button
				>
			{/if}
			{@render dispute('partner_order_number')}
		</div>
	{/if}
{/snippet}

{#snippet deviceSummary()}
	<div
		class="flashable overview"
		class:flash={flash(DEVICE_ALL)}
		onanimationend={() => endFlash(DEVICE_ALL)}
	>
		<Disclosure
			title={t.deviceDetails}
			icon={Monitor}
			inset
			bind:expanded={() => deviceOpen, showDevice}
		>
			{#snippet summary()}
				<span class="device-line">
					<span class="strong">{deviceLine || t.device}</span>
					{#if order.serial}
						<span class="muted num"
							>{order.serial_kind ? ru.devices.serialKinds[order.serial_kind] : t.serial} · {order.serial}</span
						>
					{/if}
				</span>
			{/snippet}
			<div class="details">
				{#each DEVICE_NOTES as f (f)}
					{#if order[f]}<p class="line muted">{LABELS[f]}: {order[f]}</p>{/if}
				{/each}
				{#if order.device_password || order.device_pattern}
					<span class="secrets">
						{#if order.device_password}
							<span>{t.password} {revealed ? order.device_password : '••••'}</span>
						{/if}
						{#if order.device_pattern}
							<span>
								{t.pattern}
								{revealed ? patternText(order.device_pattern) : '••••'}
							</span>
						{/if}
						<button
							type="button"
							class="reveal"
							aria-pressed={revealed}
							aria-label={revealLabel}
							onclick={() => (revealed = !revealed)}
						>
							{#if revealed}
								<EyeOff size={16} aria-hidden="true" />
							{:else}
								<Eye size={16} aria-hidden="true" />
							{/if}
						</button>
					</span>
				{/if}
				{#if !readonly}
					<Button size="sm" icon={KeyRound} onclick={editPassword}>
						{order.device_password || order.device_pattern
							? t.changeDevicePassword
							: t.addDevicePassword}
					</Button>
				{/if}
			</div>
		</Disclosure>
		{@render dispute('device_password')}
		{@render dispute('device_pattern')}
	</div>
{/snippet}

{#snippet workPicker()}
	<Popover
		bind:open={() => worksOpen, showWorks}
		label={t.typicalWork}
		align="end"
		width="calc(var(--panel-width) * 2 / 3)"
	>
		{#snippet trigger(props)}
			<Button {...props} icon={ListPlus} iconEnd={ChevronDown} size="sm">{t.typicalWork}</Button>
		{/snippet}
		<div class="work-picker">
			<TextInput
				type="search"
				ariaLabel={t.findWork}
				placeholder={t.findWork}
				autocomplete="off"
				bind:value={workQuery}
			>
				{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
			</TextInput>
			<div class="work-list" {@attach workSuggestions.keepFocus}>
				{#each workSuggestions.groups as group (group.label)}
					<div role="group" aria-label={group.label}>
						{#if group.label}
							<div class="mw-group-heading" aria-hidden="true">{group.label}</div>
						{/if}
						{#each group.items as work (work)}
							{@const added = addedWorks.has(normalizeSearch(work))}
							<button
								type="button"
								value={work}
								class="mw-option"
								disabled={added}
								aria-pressed={added}
								onclick={() => addWork(work)}
							>
								{#if added}
									<Check size={16} aria-hidden="true" />
								{:else}
									<Plus size={16} aria-hidden="true" />
								{/if}
								{work}
							</button>
						{/each}
					</div>
				{:else}
					<div class="mw-empty" role="status">{ru.common.nothingFound}</div>
				{/each}
			</div>
		</div>
	</Popover>
{/snippet}

{#snippet completed()}
	<div
		class="flashable"
		class:flash={flash(['work_done'])}
		onanimationend={() => endFlash(['work_done'])}
	>
		<div class="work-head">
			<div class="field-label">
				<label for={idOf('work_done')}>{t.workDone}</label>
				{#if !readonly}<Kbd shortcut={workspaceKeys.value.workDone} />{/if}
			</div>
			{#if !readonly && dictionaries.work_done.length > 0}{@render workPicker()}{/if}
		</div>
		<Textarea
			id={idOf('work_done')}
			placeholder={t.workHint}
			focusShortcut={workspaceKeys.value.workDone}
			disabled={readonly}
			bind:value={() => shown('work_done'), (v) => autosave.edit('work_done', v)}
		/>
		{@render dispute('work_done')}
	</div>
{/snippet}

{#snippet assignment()}
	<div
		class="flashable"
		class:flash={flash(['master_user_id'])}
		onanimationend={() => endFlash(['master_user_id'])}
	>
		<Select
			id={idOf('master_user_id')}
			label={t.master}
			labelNote={inactiveMaster ? t.inactiveMaster : undefined}
			selectedLabel={inactiveMaster}
			items={masterOptions.items}
			disabled={readonly ||
				masterOptions.disabled ||
				(!canAssignMaster && autosave.pending.master_user_id !== undefined)}
			bind:value={
				() => masterValue(shown('master_user_id')),
				(v) => autosave.commit('master_user_id', masterOf(v))
			}
		/>
	</div>
	{#if app.points.length > 0}
		<div
			class="flashable point"
			class:flash={flash(['service_point_id'])}
			onanimationend={() => endFlash(['service_point_id'])}
		>
			<Select
				id={idOf('service_point_id')}
				label={t.point}
				items={pointOptions}
				disabled={readonly}
				bind:value={
					() => shown('service_point_id') ?? NO_POINT,
					(v) => autosave.commit('service_point_id', v === null || v === NO_POINT ? null : v)
				}
			/>
		</div>
	{/if}
{/snippet}

{#snippet storageFailure()}
	{#if mayStore && rackFailure}
		<Callout tone="warning"
			>{t.storageFailed}
			{#snippet actions()}<Button size="sm" onclick={() => reload++}>{ru.common.retry}</Button
				>{/snippet}
		</Callout>
	{/if}
{/snippet}

{#snippet locationField()}
	{#if mayStore && !rackFailure && buyout && shown('storage_cell')}
		{@const cell = codeOf(shown('storage_cell'))}
		{#if cell}
			{#if readonly}
				<span>{t.storage} {cell}</span>
			{:else}
				<Button size="sm" onclick={() => autosave.commit('storage_cell', null)}
					>{ru.settlement.release(cell)}</Button
				>
			{/if}
		{/if}
	{:else if mayStore && !rackFailure && !buyout && cells.length}
		<div
			class="flashable storage"
			class:flash={flash(['storage_cell'])}
			onanimationend={() => endFlash(['storage_cell'])}
		>
			<Select
				id={idOf('storage_cell')}
				label={t.storage}
				selectedLabel={panel ? (codeOf(shown('storage_cell')) ?? undefined) : undefined}
				items={storageOptions}
				help={t.storageHelp}
				disabled={readonly}
				bind:value={
					() => codeOf(shown('storage_cell')) ?? '-',
					(v) => autosave.commit('storage_cell', cells.find((c) => c.value === v)?.ref ?? null)
				}
			/>
		</div>
	{/if}
{/snippet}

{#snippet warrantyField()}
	{@const part = shown('client_part_info')}
	{@const termLabel = part && !part.pending ? t.workWarrantyTerm : t.warrantyTerm}
	<div
		class="flashable"
		class:flash={flash(['warranty'])}
		onanimationend={() => endFlash(['warranty'])}
	>
		<div class="term">
			<div class="field-label">
				<label for={idOf('warranty')}>{termLabel}</label>
				<HelpHint title={termLabel} text={ru.help.order.warranty} />
			</div>
			<Combobox
				id={idOf('warranty')}
				items={warrantyItems}
				disabled={readonly}
				hint={isNoWarranty(order) && shown('warranty') === order.warranty
					? t.noWarranty
					: undefined}
				bind:value={() => shown('warranty'), (v) => autosave.edit('warranty', v)}
				onselect={(v) => autosave.commit('warranty', v)}
			/>
		</div>
		{@render dispute('warranty')}
		{#if part && !part.pending}
			<div class="part-note">
				<Callout tone="info" title={t.partReceived(part.name)}>
					{editor?.partWarranty.text ?? app.settings.client_part_warranty}
				</Callout>
			</div>
		{:else if part === undefined && order.client_part != null}
			<Callout tone="info">{t.partReceived(order.client_part)}</Callout>
		{/if}
	</div>
{/snippet}

{#snippet repair()}
	<Section title={t.repair} icon={Wrench} region>
		{#if order.device?.warranty_state}
			{#key order.id}<WarrantyDecision {order} {editor} {readonly} />{/key}
		{/if}
		{#if app.statusById(order.status_id)?.kind !== 'issued'}
			{#if warrantyCases.failed}
				<Callout tone="warning">
					{t.warrantyLoadFailed}
					{#snippet actions()}
						<Button size="sm" aria-label={t.retryWarrantyCases} onclick={warrantyCases.retry}
							>{ru.common.retry}</Button
						>
					{/snippet}
				</Callout>
			{:else if warrantyCases.active}
				{@const current = warrantyCases.active}
				<section class="complaint" aria-label={t.warrantyComplaint}>
					<div class="line">
						<strong>{t.warrantyComplaint}</strong>
						<time class="num" datetime={current.at}>{formatDate(current.at)}</time>
					</div>
					<p>{current.complaint}</p>
					<p>
						Обращение принято до обновления. У него общий расчёт с прежним ремонтом. Проверьте сумму
						перед выдачей.
					</p>
					<a href={resolve(`orders/${order.id}#warranty-cases`)} onclick={onwarranty}
						>{t.allWarrantyCases}</a
					>
				</section>
			{/if}
		{/if}
		<div
			class="flashable"
			class:flash={flash(['malfunction'])}
			onanimationend={() => endFlash(['malfunction'])}
		>
			<Textarea
				id={idOf('malfunction')}
				label={t.malfunction}
				minRows={compactDevice ? 1 : 2}
				focusShortcut={workspaceKeys.value.malfunction}
				disabled={readonly}
				bind:value={() => shown('malfunction'), (v) => autosave.edit('malfunction', v)}
			/>
			{@render dispute('malfunction')}
		</div>

		<div class="assignments">
			{@render assignment()}
			{@render locationField()}
		</div>
		{@render dispute('master_user_id')}
		{@render dispute('service_point_id')}
		{@render dispute('storage_cell')}
		{@render storageFailure()}
		{@render completed()}
		{@render warrantyField()}
	</Section>
{/snippet}

{#snippet paymentsBlock()}
	<OrderPayments
		bind:this={moneySection}
		{order}
		{payments}
		{total}
		masters={dictionaries.masters}
		canEdit={app.can('cash')}
		canEditOrder={!readonly && app.can('orders_edit')}
		{onresolve}
		onprepare={async () => {
			const current = editor;
			const id = order.id;
			// Ошибка сохранения текста видна в карточке и не мешает принять деньги.
			await current?.flush();
			return current === editor && order.id === id && payments?.orderId === id;
		}}
		pending={autosave.state === 'saving' || autosave.state === 'error' || conflicts.size > 0}
		prepayment={statusKind !== 'issued'}
	>
		{#if estimate}
			<p class="line muted num">{t.estimate} {estimate}</p>
		{/if}
		<div class="money">
			{#each fields as f (f)}
				<div class="flashable" class:flash={flash([f])} onanimationend={() => endFlash([f])}>
					{#if f === 'discount_rule' || f === 'urgency_rule'}
						<AdjustmentInput
							id={idOf(f)}
							label={LABELS[f] ?? f}
							price={invalid.final_price ? null : shown('final_price')}
							urgency={f === 'urgency_rule'}
							bind:invalid={invalid[f]}
							oninvalid={() => autosave.discard(f)}
							disabled={readonly || buyout || freeWarranty}
							bind:value={() => shown(f), (v) => autosave.edit(f, v)}
						/>
					{:else}
						<MoneyInput
							id={idOf(f)}
							label={LABELS[f]}
							help={HELP[f]}
							nullable={f === 'final_price'}
							disabled={readonly || ((buyout || freeWarranty) && f === 'final_price')}
							bind:invalid={invalid[f]}
							bind:value={() => money(f), (v) => setMoney(f, v)}
						/>
					{/if}
					{@render dispute(f)}
					{#if f === 'extra_costs' && partsTotal > 0 && !invalid[f]}
						{@const extra = money(f) ?? 0}
						<p class="cost num">
							{t.cost(
								formatMoney(orderCost(extra, partsTotal)),
								formatMoney(extra),
								formatMoney(partsTotal)
							)}
						</p>
					{/if}
				</div>
			{/each}
		</div>
	</OrderPayments>
{/snippet}

{#snippet flags()}
	<div class="marks">
		{#each ['need_call', 'need_parts'] as const as f (f)}
			<div class="flashable" class:flash={flash([f])} onanimationend={() => endFlash([f])}>
				<Switch
					label={LABELS[f] ?? f}
					help={HELP[f]}
					disabled={readonly}
					bind:checked={() => shown(f), (v) => autosave.commit(f, v)}
				/>
				{@render dispute(f)}
			</div>
		{/each}
	</div>
{/snippet}

{#snippet internalNote()}
	<div
		class="flashable"
		class:flash={flash(['internal_comment'])}
		onanimationend={() => endFlash(['internal_comment'])}
	>
		<Textarea
			id={idOf('internal_comment')}
			label={t.comment}
			disabled={readonly}
			bind:value={() => shown('internal_comment'), (v) => autosave.edit('internal_comment', v)}
		/>
		{@render dispute('internal_comment')}
	</div>
{/snippet}

<div
	class="fields"
	class:panel
	class:embedded={columns > 0}
	class:split={columns > 1}
	class:triple={columns === 3}
	onfocusout={leave}
>
	<div class="intro" data-order-section={t.client}>
		{#if conflicts.size > 0}
			<Callout tone="warning" title={t.conflictTitle}>{t.conflictText}</Callout>
		{/if}

		{#if (statusKind === 'ready' && app.activePoints.length > 0) || order.pickup_point_id != null || conflicts.has('pickup_point_id')}
			<div
				class="flashable"
				class:flash={flash(['pickup_point_id'])}
				onanimationend={() => endFlash(['pickup_point_id'])}
			>
				<Select
					id={idOf('pickup_point_id')}
					label={t.pickup}
					items={pickupOptions}
					disabled={readonly}
					bind:value={
						() => shown('pickup_point_id') ?? NO_POINT,
						(v) => autosave.commit('pickup_point_id', v === NO_POINT ? null : v)
					}
				/>
				{@render dispute('pickup_point_id')}
			</div>
		{/if}

		<Card {padding}>
			<div
				class="client-bar"
				role={columns > 1 ? 'region' : undefined}
				aria-label={columns > 1 ? t.client : undefined}
			>
				{#if panel}
					<div
						class="contact"
						role={compactDevice ? 'region' : undefined}
						aria-label={compactDevice ? t.client : undefined}
					>
						{#if columns > 1}<span class="client-heading"
								><UserRound size={16} aria-hidden="true" />{t.client}</span
							>
						{:else}<UserRound size={16} aria-hidden="true" />{/if}
						<div class:contact-lines={compactDevice} class:client-data={!compactDevice}>
							{@render clientLines()}
						</div>
						<div class="contact-actions">{@render clientActions()}</div>
					</div>
					{#if compactDevice}{@render deviceSummary()}{/if}
				{:else}
					<Section title={t.client} icon={UserRound} actions={clientActions} region>
						<div class="client-data">{@render clientLines()}</div>
					</Section>
				{/if}
				{#if order.device && !order.deleted_at}
					<div class="device-history">
						<Button
							icon={History}
							size="sm"
							variant="ghost"
							onclick={() => deviceWindow.open({ id: order.id, clientId: order.client_id, editor })}
							>{ru.devices.history}</Button
						>
						{#if order.device.related_order_id && !order.device.warranty_state}
							<span>{ru.devices.repeated} · № {order.device.related_order_id}</span>
						{/if}
					</div>
				{/if}
				{#if checklist}<div class="inspection">{@render checklist()}</div>{/if}
			</div>
		</Card>
	</div>
	<div class="pair">
		<div class="repair-card" data-order-section={t.repair}>
			<Card {padding}>{@render repair()}</Card>
		</div>
		<div class="money-card" data-order-section={t.money}>
			<Card {padding}>{@render paymentsBlock()}</Card>
		</div>
		{@render extraWarranty?.()}
		{#if editDevice}
			<div class="device-card" data-order-section={t.device}>
				<Card {padding}>
					<Section title={t.device} icon={Monitor} region>
						<div class="device">
							{#each DEVICE as f (f)}
								{@const related: OrderField[] = f === 'serial' ? [f, 'serial_kind'] : [f]}
								<div
									hidden={compactDevice && (f === 'device_pattern' || f === 'device_password')}
									class="flashable"
									class:flash={flash(related)}
									onanimationend={() => endFlash(related)}
								>
									{#if isChoice(f)}
										<Combobox
											id={idOf(f)}
											label={LABELS[f]}
											items={choiceItems[f]}
											disabled={readonly}
											bind:value={() => shown(f), (v) => autosave.edit(f, v)}
											onselect={(v) => autosave.commit(f, v)}
										/>
									{:else if f === 'serial'}
										<SerialField
											id={idOf(f)}
											label={t.serial}
											disabled={readonly}
											bind:value={() => shown('serial'), editSerial}
											bind:kind={() => serialKind, chooseKind}
										/>
									{:else if f === 'device_pattern'}
										<PatternField
											id={idOf(f)}
											label={t.devicePattern}
											disabled={readonly}
											value={shown(f)}
											onchange={(v) => autosave.commit(f, v)}
										/>
									{:else}
										<TextInput
											id={idOf(f)}
											label={LABELS[f]}
											type={f === 'device_password' ? 'password' : 'text'}
											revealable={f === 'device_password'}
											autocomplete="off"
											disabled={readonly}
											bind:value={() => shown(f), (v) => autosave.edit(f, v)}
										/>
									{/if}
									{#if !compactDevice || !secretField(f)}{@render dispute(f)}{/if}
								</div>
							{/each}
							{#each DEVICE_NOTES as f (f)}
								<div
									class="flashable"
									class:flash={flash([f])}
									onanimationend={() => endFlash([f])}
								>
									<MultiCombobox
										bind:this={notes[f]}
										id={idOf(f)}
										label={LABELS[f] ?? f}
										options={(f === 'completeness'
											? dictionaries.completeness
											: dictionaries.condition) ?? []}
										allowCustom
										commitOnBlur
										placeholder={columns > 1 ? t.addNote : ru.intake.pickOrType}
										disabled={readonly}
										bind:selected={
											() => splitChips(shown(f)), (values) => autosave.commit(f, joinChips(values))
										}
									/>
									{@render dispute(f)}
								</div>
							{/each}
						</div>
					</Section>
				</Card>
			</div>
		{/if}
		<div class="service-card" data-order-section={t.service}>
			<Card {padding}>
				<Section title={t.service} icon={NotebookPen} region>
					{@render flags()}
					{@render internalNote()}
					{#if comments}
						<div class="comments">{@render comments()}</div>
					{/if}
				</Section>
			</Card>
		</div>
		{@render extraPhotos?.()}
	</div>
</div>

{#if panel && !readonly}
	<Dialog bind:open={passwordOpen} title={t.devicePasswordTitle} size="sm">
		<form
			class="password-form"
			onsubmit={(e) => {
				e.preventDefault();
				savePassword();
			}}
		>
			<TextInput
				label={ru.password.next}
				type="password"
				autocomplete="off"
				revealable
				bind:value={passwordDraft}
			/>
			<PatternField
				label={t.devicePattern}
				value={patternDraft}
				onchange={(v) => (patternDraft = v)}
			/>
		</form>
		{#snippet footer()}
			<Button onclick={() => (passwordOpen = false)}>{ru.common.cancel}</Button>
			<Button variant="primary" shortcut="Mod+Enter" onclick={savePassword}>{ru.orders.save}</Button
			>
		{/snippet}
	</Dialog>
{/if}

<style>
	.intro,
	.pair {
		display: contents;
	}
	.fields.embedded {
		display: contents;
	}
	.embedded .intro {
		grid-column: 1/-1;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--gutter);
	}
	.split .pair {
		grid-column: 1 / -1;
		display: grid;
		grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
		gap: var(--gutter);
	}
	.triple .pair {
		grid-column: 1/3;
	}
	.split .inspection,
	.split .client-bar,
	.client-heading {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.client-heading {
		font-weight: 600;
		padding-right: var(--space-3);
		border-right: 1px solid var(--border);
	}
	.client-heading :global(svg) {
		color: var(--accent-text);
	}
	.split .contact {
		flex: 1 1 auto;
		align-items: center;
	}
	.split .contact-actions {
		margin-inline-start: 0;
	}
	.split .client-data {
		align-items: center;
		gap: var(--space-2);
	}
	.split .device-history,
	.split .inspection {
		margin-top: 0;
	}
	.split .pair > div > :global(.card) {
		height: 100%;
		box-sizing: border-box;
	}
	.split .device-card {
		grid-column: 2;
		grid-row: 1;
	}
	.split .service-card {
		grid-column: 2;
		grid-row: 2;
	}
	.split .money-card {
		grid-column: 1;
		grid-row: 2;
	}
	.split .assignments {
		flex-wrap: wrap;
	}
	.split .assignments > .point {
		flex-basis: 100%;
		order: 1;
	}
	.split .device > .flashable:nth-child(-n + 3) {
		grid-column: span 3;
	}
	.split .device > .flashable:first-child {
		grid-column: 1/-1;
	}
	.split .device {
		row-gap: var(--space-2);
	}

	.device-history {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
		margin-top: var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.inspection {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	.fields.panel {
		gap: var(--space-2);
	}
	.fields :global(.mw-box) {
		background: var(--surface-2);
	}
	.panel :global(.mw-box.multiline) {
		padding-block: var(--space-1-5);
	}
	.contact {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: start;
	}
	.client-data {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2) var(--space-4);
		overflow-wrap: anywhere;
	}
	.contact-lines {
		flex: 1 1 8rem;
		min-width: 0;
	}
	.contact > :global(svg) {
		margin-top: var(--space-0-5);
		color: var(--accent-text);
	}
	.partner-text {
		color: var(--info-text);
	}
	.partner :global(.btn) {
		align-self: flex-start;
		padding-inline: 0;
		color: var(--accent-text);
	}
	.contact-lines,
	.device-line,
	.details {
		display: flex;
		flex-direction: column;
		gap: var(--space-0-5);
		overflow-wrap: anywhere;
		font-weight: 400;
	}
	.contact-actions,
	.open-client,
	.field-label {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.contact-actions {
		align-self: center;
		margin-inline-start: auto;
	}
	.contact a,
	.client-data a,
	.open-client {
		color: var(--accent-text);
		text-decoration: none;
	}
	.contact a:hover,
	.client-data a:hover,
	.open-client:hover {
		text-decoration: underline;
	}
	.overview,
	.term,
	.comments {
		border-top: 1px solid var(--border);
	}
	.flashable.overview {
		margin-top: var(--space-2);
		border-radius: 0;
	}
	.details {
		gap: var(--space-2);
		align-items: flex-start;
		padding: var(--space-2) 0 0 var(--space-6);
	}
	.details :global(.btn) {
		max-width: 100%;
	}
	.assignments {
		display: flex;
		gap: var(--space-3);
		align-items: flex-end;
	}
	.panel .assignments {
		gap: var(--space-2);
	}
	.assignments > .flashable {
		flex: 1;
	}
	.assignments > .storage {
		flex-grow: 1.16;
	}
	.panel .assignments :global(.mw-box.select) {
		padding-inline: var(--space-2);
		gap: var(--space-1);
	}
	.term,
	.comments {
		padding-top: var(--space-2);
	}
	.part-note {
		white-space: pre-line;
		overflow-wrap: anywhere;
	}
	.term {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		align-items: center;
		gap: var(--space-3);
	}
	.field-label {
		font-size: var(--text-sm);
		color: var(--text-2);
		font-weight: 500;
	}
	.work-head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1);
		margin-bottom: var(--space-1);
	}
	.work-head :global(.btn) {
		max-width: 100%;
	}
	.work-head :global(.btn[aria-expanded='true']) {
		border-color: var(--accent);
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.work-picker {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		max-height: calc(var(--bits-popover-content-available-height, 100dvh) - var(--space-8));
	}
	.work-list {
		overflow-y: auto;
		max-height: var(--popup-max-height);
	}
	.work-list button {
		justify-content: flex-start;
		gap: var(--space-2);
		width: 100%;
		min-height: var(--control-md);
		font: inherit;
		text-align: left;
		overflow-wrap: anywhere;
		border: none;
		background: none;
		color: var(--text);
		outline-offset: calc(-1 * var(--space-1));
	}
	.work-list :global(svg) {
		flex: none;
	}
	.work-list button:hover:not(:disabled) {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.work-list button:disabled {
		color: var(--accent-text);
		font-weight: 500;
		cursor: default;
	}
	.panel .money {
		row-gap: var(--space-2);
	}
	.panel .marks {
		justify-content: space-between;
	}
	:global([data-width='xs']) .details {
		padding-left: 0;
	}
	:global([data-width='xs']) .assignments {
		flex-wrap: wrap;
	}
	:global([data-width='xs']) .assignments > .storage {
		flex-basis: 100%;
	}
	:global([data-width='xs']) .term {
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-1);
	}
	.fields {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
	}
	.complaint {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border-inline-start: var(--space-1) solid var(--accent);
		border-radius: var(--radius-md);
		background: var(--accent-soft);
		overflow-wrap: anywhere;
	}
	.complaint p {
		margin: 0;
		white-space: pre-wrap;
	}
	.complaint time {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.complaint a {
		justify-self: start;
		font-size: var(--text-sm);
	}
	.strong {
		font-weight: 500;
	}
	.muted {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	a,
	.link {
		color: var(--accent);
	}
	.open-client {
		align-self: center;
		font-size: var(--text-sm);
	}
	.link {
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		font-size: var(--text-sm);
		cursor: pointer;
	}
	.link:hover {
		text-decoration: underline;
	}
	.secrets {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.reveal {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		vertical-align: middle;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-3);
		cursor: pointer;
	}
	.reveal:hover {
		color: var(--text);
	}
	.password-form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.device {
		display: grid;
		grid-template-columns: repeat(6, minmax(0, 1fr));
		align-items: start;
		gap: var(--space-3);
	}
	.device > .flashable {
		grid-column: span 3;
	}
	/* Тип, бренд и модель идут в первой строке. Остальные поля образуют пары. */
	.device > .flashable:nth-child(-n + 3) {
		grid-column: span 2;
	}
	.money {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		align-items: start;
		gap: var(--space-3);
	}
	.marks {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
	}
	.cost {
		margin: var(--space-1) 0 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.flashable:not([hidden]) {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
		border-radius: var(--radius-md);
	}
	/* Taken from another computer: a short highlight (spec 6.2). */
	.flash {
		animation: flash var(--duration-flash) var(--ease-out);
	}
	@keyframes flash {
		from {
			background: var(--warning-soft);
			box-shadow: 0 0 0 var(--space-1) var(--warning-soft);
		}
	}
	@media (pointer: coarse) {
		.reveal,
		.link {
			min-width: var(--control-md);
			min-height: var(--control-md);
		}
	}
	:global([data-width='xs']) .fields:not(.panel) {
		gap: var(--space-3);
	}
	:global([data-width='xs']) .device {
		display: flex;
		flex-direction: column;
		align-items: stretch;
	}
	:global([data-width='xs']) .money {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
