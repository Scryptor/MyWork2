<!-- Приёмка. Черновик хранится на этом устройстве, фотографии — на сервере под ключом черновика.
     «Ещё устройство» принимает заказ и оставляет того же клиента в новой форме. -->
<script lang="ts">
	import FileText from '@lucide/svelte/icons/file-text';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import Printer from '@lucide/svelte/icons/printer';
	import CircleCheckBig from '@lucide/svelte/icons/circle-check-big';
	import Tag from '@lucide/svelte/icons/tag';
	import Monitor from '@lucide/svelte/icons/monitor';
	import NotebookPen from '@lucide/svelte/icons/notebook-pen';
	import Wallet from '@lucide/svelte/icons/wallet';
	import Wrench from '@lucide/svelte/icons/wrench';
	import Card from '#lib/ui/Card.svelte';
	import CalendarClock from '@lucide/svelte/icons/calendar-clock';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import History from '@lucide/svelte/icons/history';
	import Info from '@lucide/svelte/icons/info';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Plus from '@lucide/svelte/icons/plus';
	import { shortcutHint, workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import { tick, untrack } from 'svelte';
	import { on } from 'svelte/events';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { getToken } from '#lib/api/session.js';
	import {
		formatDay,
		formatTime,
		localDateTimeValue,
		parseLocalDateTime,
		paymentTime
	} from '#lib/format/date.js';
	import OrderDateTime from '#lib/ui/OrderDateTime.svelte';
	import PaymentFields from '#lib/ui/PaymentFields.svelte';
	import PaymentPoint from '#lib/cash/PaymentPoint.svelte';
	import type { Client } from '$api/Client';
	import type { DictionaryKind } from '$api/DictionaryKind';
	import type { Order } from '$api/Order';
	import type { OrderListItem } from '$api/OrderListItem';
	import { discardDraft } from '#lib/api/attachments.js';
	import { addDictionaryItem, dictionaryUsage, listDictionary } from '#lib/api/catalogs.js';
	import { ApiError, errorMessage, errorReason } from '#lib/api/client.js';
	import { listMasters } from '#lib/api/masters.js';
	import { createOrder } from '#lib/api/orders.js';
	import { createValueSuggestions } from '#lib/orders/value-suggestions.svelte.js';
	import { uncertainWrite } from '#lib/orders/write-context.js';
	import { app } from '#lib/app/context.svelte.js';
	import { PhoneDefault } from '#lib/settings/phone-default.svelte.js';
	import { sessionEpoch } from '#lib/app/session-reset.js';
	import { isTextComposition, registerHotkey, submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { readStorage, removeStorage, writeStorage } from '#lib/design/storage.js';
	import { ru } from '#lib/i18n/ru.js';
	import { emitOrderChanged } from '#lib/orders/events.js';
	import {
		masterChoices,
		masterOf,
		masterValue,
		orderMasterChoices,
		type MasterList
	} from '#lib/orders/masters.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import { createDraftMedia, type Media } from '#lib/orders/photos.svelte.js';
	import ChecklistButton from '#lib/checklists/ChecklistButton.svelte';
	import {
		hasTemplateChanges,
		saveIntakeTemplate,
		templateChangeLabel
	} from '#lib/checklists/intake-template.js';
	import { modelDevice } from '#lib/checklists/suggestions.js';
	import { preferredThermal, canUseThermal } from '#lib/labels/routing.svelte.js';
	import { printDocuments, openPreview } from '#lib/print/print.svelte.js';
	import { printSettings } from '#lib/print/settings.svelte.js';
	import { intakeCopyItems } from '#lib/print/intake-copies.js';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import Button from '#lib/ui/Button.svelte';
	import ChipGroup from '#lib/ui/ChipGroup.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import MultiCombobox from '#lib/ui/MultiCombobox.svelte';
	import PatternField from '#lib/ui/PatternField.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import ClientStep, { PHONE_ID } from './ClientStep.svelte';
	import CompatibleParts from './CompatibleParts.svelte';
	import ImeiField from './ImeiField.svelte';
	import {
		acceptedAnswer,
		applyDevice,
		unlinkDevice,
		attemptOf,
		emptyDraft,
		claimDraft,
		checkTemplateDevice,
		finishClientName,
		INTAKE_DRAFT_KEY,
		intakeStatuses,
		lateAnswer,
		mergeSuggestions,
		missingRequired,
		phoneIssue,
		newDraftKey,
		parseDraft,
		photoLock,
		photosMayBeOrders,
		prepareTemplatePublication,
		readRecord,
		selectedMalfunctions,
		setReceivedAt,
		startsAnotherOrder,
		storeDraft,
		suggestPaymentTime,
		toNewOrder,
		updateMalfunctionChips,
		withPrefill,
		type IntakeDraft,
		type RequiredKey
	} from './draft.js';
	import type { DeviceSummary } from '$api/DeviceSummary';
	import DeviceChoice from './DeviceChoice.svelte';
	import IntakeAside from './IntakeAside.svelte';
	import IntakePhotos, { MAX_INTAKE_PHOTOS } from './IntakePhotos.svelte';
	import {
		intake,
		intakePrintJob,
		intakePrintOptions,
		printSheet,
		type IntakeAction
	} from './intake.svelte.js';
	import { loadDictionaries } from './ranking.js';

	const t = ru.intake;
	const NEXT_SHORTCUT = 'Mod+Shift+Enter';
	const nextHint = shortcutHint(NEXT_SHORTCUT);
	/** Пауза перед записью черновика. */
	const PAUSE_MS = 300;
	/** Chips of «Частые неисправности»: the first ones of the dictionary. */
	const FREQUENT = 12;

	type MoneyKey = 'estimateFrom' | 'estimateTo' | 'prepayment';
	/** «Оценка до» shares the hint of «Оценка от», next to it. */
	const MONEY_FIELDS: Record<MoneyKey, { label: string; id: string; help?: readonly string[] }> = {
		estimateFrom: {
			label: t.estimateFrom,
			id: 'intake-estimate-from',
			help: ru.help.intake.estimate
		},
		estimateTo: { label: t.estimateTo, id: 'intake-estimate-to' },
		prepayment: { label: t.prepayment, id: 'intake-prepayment', help: ru.help.intake.prepayment }
	};
	const MONEY_KEYS = Object.keys(MONEY_FIELDS) as MoneyKey[];

	/** The fields that can show an error, in the order of the form, with the element to focus. */
	const FIELDS = {
		receivedAt: 'intake-received-at',
		contact: PHONE_ID,
		phones: PHONE_ID,
		client: PHONE_ID,
		deviceType: 'intake-type',
		brand: 'intake-brand',
		model: 'intake-model',
		completeness: 'intake-completeness',
		condition: 'intake-condition',
		malfunction: 'intake-malfunction',
		status: 'intake-status',
		estimateFrom: MONEY_FIELDS.estimateFrom.id,
		estimateTo: MONEY_FIELDS.estimateTo.id,
		prepayment: MONEY_FIELDS.prepayment.id,
		paymentTime: 'intake-payment-time'
	} as const;
	type FieldKey = keyof typeof FIELDS;
	/** The fields of the server's validation errors. */
	const SERVER_FIELDS: Record<string, FieldKey> = {
		received_at: 'receivedAt',
		full_name: 'contact',
		phones: 'phones',
		client_id: 'client',
		device_type: 'deviceType',
		brand: 'brand',
		model: 'model',
		malfunction: 'malfunction',
		status_id: 'status',
		estimate_from: 'estimateFrom',
		estimate_to: 'estimateTo',
		prepayment: 'prepayment',
		payment_time: 'paymentTime'
	};

	const KINDS = [
		'device_type',
		'brand',
		'color',
		'completeness',
		'condition',
		'malfunction',
		'client_source',
		'client_part'
	] as const satisfies readonly DictionaryKind[];
	type Kind = (typeof KINDS)[number];
	/** Lists whose values most used in orders come first. */
	const RANKED: readonly Kind[] = ['completeness', 'condition'];
	type ListKey = 'completeness' | 'condition';
	const LIST_KEYS: readonly ListKey[] = ['completeness', 'condition'];
	const noDictionaries = () =>
		Object.fromEntries(KINDS.map((k) => [k, [] as string[]])) as Record<Kind, string[]>;

	const phoneDefault = new PhoneDefault(() => app.settings.phone_country);
	let draft = $state<IntakeDraft>(emptyDraft(app.settings, app.statuses));
	let partnerOpen = $state(false);
	let partnerInput = $state<HTMLInputElement | null>(null);

	async function openPartner() {
		partnerOpen = true;
		await tick();
		partnerInput?.focus();
	}
	const canEditDate = $derived(app.can('orders_create') && app.can('order_dates_edit'));
	const received = $derived(draft.receivedAt ? parseLocalDateTime(draft.receivedAt) : null);
	let dateTrigger = $state<HTMLButtonElement>();
	let editingDate = $state(false);
	let dateValue = $state('');
	let invalidDate = $state(false);
	let formElement: HTMLDivElement;
	let continuing = $state(false);
	let previous = $state.raw<{ id: number; clientId: number; message: string } | null>(null);
	let dictionaries = $state.raw(noDictionaries());
	let masters = $state.raw<MasterList>(null);
	let attempted = $state(false);
	/**
	 * Text typed in «Комплектность» or «Внешнее состояние» and not added: it stops «Принять» until Enter
	 * adds it or the field is cleared. It is never added by itself (it may be a piece of a search).
	 */
	let pending = $state<Record<ListKey, string>>({ completeness: '', condition: '' });
	let submitError = $state<string | null>(null);
	let deviceRevision = $state(0);
	let deviceChoice = $state<ReturnType<typeof DeviceChoice>>();
	const checkingSource = $derived(!!draft.device?.related_order_id && !deviceChoice?.sourceReady());
	/** The draft as it was when `submitError` was shown: any edit since then hides it. */
	let errorFor = '';
	/**
	 * The photos of the draft. Kept while the sheet is closed: uploads on their way go on and show again
	 * at the next opening of the same draft.
	 */
	let media = $state.raw<Media | null>(null);
	let showFrequent = $state(false);
	let printChecklist = $state(false);
	let stickerOverride = $state<boolean>();
	const thermal = $derived(preferredThermal());
	const sticker = $derived(
		stickerOverride ?? (thermal ? thermal.automatic : printSettings.onIntake.sticker)
	);
	const stickerName = $derived(
		!thermal
			? ru.print.documents.sticker
			: !canUseThermal()
				? 'Наклейка · термопечать недоступна'
				: thermal.automatic && stickerOverride === undefined
					? 'Наклейка · термопринтер'
					: 'Наклейка · предпросмотр'
	);
	const actLabel = $derived(
		draft.device?.warranty ? ru.print.documents.warranty_intake_act : ru.print.documents.intake_act
	);
	const acceptHint = $derived(
		[printSettings.onIntake.act && actLabel, sticker && stickerName, printChecklist && t.checklist]
			.filter(Boolean)
			.join(' · ') || t.withoutPrint
	);
	const printItems = $derived.by<MenuItem[]>(() => {
		const run = (action: IntakeAction) => void accept('close', action);
		const choices: MenuItem[] = draft.device?.warranty
			? [{ label: actLabel, icon: FileText, onselect: () => run('act') }]
			: [{ heading: actLabel }, ...intakeCopyItems(run)];
		choices.push(
			{ separator: true },
			{ heading: t.printExtras },
			{
				label: stickerName,
				icon: Tag,
				checked: sticker,
				onselect: () => (stickerOverride = !sticker)
			}
		);
		if (draft.checklist)
			choices.push({
				label: t.checklist,
				icon: ListChecks,
				checked: printChecklist,
				onselect: () => (printChecklist = !printChecklist)
			});
		choices.push({ separator: true });
		if (sticker || printChecklist)
			choices.push({
				label:
					sticker && printChecklist
						? t.stickerAndChecklist
						: sticker
							? t.onlySticker
							: t.onlyChecklist,
				icon: Printer,
				onselect: () => run('extras')
			});
		choices.push({ label: t.withoutPrint, icon: CircleCheckBig, onselect: () => run('none') });
		return choices;
	});
	let mediaKey = '';
	let sendingKey: string | null = null;
	/** Keys whose photos need no deletion: sent with an order, or deleted already. */
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping, nothing renders it
	const settled = new Set<string>();
	let serverErrors = $state.raw<Partial<Record<FieldKey, string>>>({});
	/** Money fields holding text that is not an amount: the order is not accepted until they are fixed. */
	let wrongMoney = $state<Record<MoneyKey, boolean>>({
		estimateFrom: false,
		estimateTo: false,
		prepayment: false
	});

	// The draft is written a moment after the last change; closing writes it at once.
	let written = '';
	let opened = '';
	let openingToken: string | null = null;
	let saveTimer: ReturnType<typeof setTimeout> | undefined;

	// Every opening starts from the draft of this device (and the client asked for), with fresh dictionaries.
	let wasOpen = false;
	$effect.pre(() => {
		const open = intake.isOpen;
		untrack(() => {
			if (open && !wasOpen) begin();
			wasOpen = open;
		});
	});

	function begin() {
		void phoneDefault.refresh(true);
		previous = null;
		// A draft of another user (the device was passed on) is not offered, and goes.
		const raw = readStorage(INTAKE_DRAFT_KEY);
		const claimed = claimDraft(raw, app.me.user_id);
		if (claimed === null) removeStorage(INTAKE_DRAFT_KEY);
		else writeStorage(INTAKE_DRAFT_KEY, claimed);
		const stored = parseDraft(claimed, app.settings, app.statuses);
		if (!app.can('cash')) stored.prepayment = null;
		if (stored.prepayment && !stored.paymentTime)
			stored.paymentTime = suggestPaymentTime(stored, serverClock.now());
		const next = withPrefill(
			stored,
			intake.prefill,
			app.settings,
			app.statuses,
			storedKey(claimed)
		);
		const before = storedKey(raw);
		if (before !== null && before !== next.key) {
			if (photosMayBeOrders(stored)) settled.add(before);
			release(before);
		}
		startDraft(next);
		// Принятый черновик заменяем сразу, чтобы не предложить его при следующем открытии.
		if (next !== stored && (stored.acceptedAs !== null || intake.prefill.device)) keep();
		if (intake.prefill.device && next === stored) showError(ru.devices.blocked);
	}

	function startDraft(next: IntakeDraft) {
		partnerOpen = Boolean(next.partnerOrderNumber.trim());
		editingDate = false;
		showFrequent = false;
		printChecklist = false;
		stickerOverride = undefined;
		next.owner = app.me.user_id;
		// В черновике или настройках мог остаться другой мастер.
		if (!canAssignMaster && next.masterId !== app.me.user_id) next.masterId = null;
		written = JSON.stringify(next);
		opened = written;
		openingToken = getToken();
		draft = next;
		rememberDevice();
		attempted = false;
		pending = { completeness: '', condition: '' };
		submitError = null;
		serverErrors = {};
		wrongMoney = { estimateFrom: false, estimateTo: false, prepayment: false };
		openDictionaries();
		photosOf(draft.key);
	}

	// Право могли снять после сохранения черновика или во время приёма.
	$effect.pre(() => {
		if (!intake.isOpen || canEditDate) return;
		editingDate = false;
		if (draft.receivedAt) untrack(() => setReceivedAt(draft, null, serverClock.now()));
	});

	function closeDate() {
		editingDate = false;
		dateTrigger?.focus({ preventScroll: true });
	}

	function toggleDate() {
		if (editingDate) return closeDate();
		// Подсказки полей формы иначе продолжат принимать клавиши поверх выбора даты.
		layers.dismissPopups();
		dateValue = draft.receivedAt ?? localDateTimeValue(serverClock.now());
		invalidDate = false;
		editingDate = true;
	}

	function applyDate(value: string | null) {
		if (!canEditDate || intake.formLocked || (value !== null && invalidDate)) return;
		setReceivedAt(draft, value, serverClock.now());
		closeDate();
	}

	// В WebKit после касания кнопки фокус может остаться на самом окне. Сначала
	// даём сетке закрыться по Escape, потом перехватываем клавишу до диалога.
	function dateKeys(node: HTMLElement) {
		node.scrollIntoView?.({ block: 'start' });
		node.focus({ preventScroll: true });
		const sheet = node.closest<HTMLElement>('[role="dialog"]') ?? node;
		return on(sheet, 'keydown', (event) => {
			if (event.defaultPrevented || isTextComposition(event) || !layers.takesInput(node)) return;
			const confirm =
				event.key === 'Enter' &&
				event.target instanceof HTMLInputElement &&
				!event.ctrlKey &&
				!event.metaKey;
			if (!confirm && event.key !== 'Escape') return;
			event.preventDefault();
			event.stopPropagation();
			if (event.repeat) return;
			if (confirm) applyDate(dateValue);
			else closeDate();
		});
	}

	/** The key of a stored draft, if it has one. */
	function storedKey(json: string | null): string | null {
		if (json === null) return null;
		const key = (readRecord(json) as { key?: unknown } | null)?.key;
		return typeof key === 'string' && key !== '' ? key : null;
	}

	/**
	 * The photos of a draft that is left for good go from the server, once the uploads on their way are
	 * done; no more are added to it. Without a connection the server removes them itself a day later.
	 */
	function release(key: string) {
		if (key === sendingKey) return;
		const photos = media !== null && mediaKey === key ? media : null;
		photos?.retire();
		if (settled.has(key)) return;
		settled.add(key);
		void (photos?.idle() ?? Promise.resolve()).then(() => discardDraft(key)).catch(() => {});
	}

	/** Why photos cannot be added to the draft now (for «Повторить» of a failed upload); null if they can. */
	function photosBlocked(): string | null {
		if (intake.submitting) return t.photosSending;
		const why = photoLock(draft);
		return why === 'accepted' ? t.photosAccepted : why === 'unanswered' ? t.photosUnanswered : null;
	}

	/** The photos of the draft with this key, read again from the server. */
	function photosOf(key: string) {
		if (media !== null && mediaKey === key) {
			void media.reload();
			return;
		}
		media?.retire();
		media = createDraftMedia(key, undefined, {
			max: MAX_INTAKE_PHOTOS,
			limitMessage: t.photoLimit,
			locked: photosBlocked
		});
		mediaKey = key;
	}

	/** The draft becomes another one (another client, an attempt the server refuses): a new key. */
	function renew() {
		draft.checklist = null;
		draft.templateChange = null;
		printChecklist = false;
		stickerOverride = undefined;
		changeKey();
	}

	function changeKey() {
		const old = draft.key;
		// An accepted draft's photos are the order's; an attempt without an answer may still take them.
		if (photosMayBeOrders(draft)) settled.add(old);
		release(old);
		draft.key = newDraftKey();
		draft.attempt = null;
		draft.acceptedAs = null;
		photosOf(draft.key);
	}

	/**
	 * «Принять» of `form` got no answer in time: the server may have made the order. The draft remembers
	 * what that first attempt asked for, here or in the storage when the sheet is closed.
	 */
	function unanswered(form: IntakeDraft) {
		const attempt = attemptOf(form);
		if (intake.isOpen) {
			if (draft.key === form.key) draft.attempt ??= attempt;
			return;
		}
		const json = readStorage(INTAKE_DRAFT_KEY);
		const stored = json === null ? null : parseDraft(json, app.settings, app.statuses);
		if (stored?.key === form.key && stored.attempt === null) storeDraft({ ...stored, attempt });
	}

	/** Photos are on their way: the draft that holds their key is written at once. */
	function keep() {
		clearTimeout(saveTimer);
		saveTimer = undefined;
		storeDraft(draft);
		written = JSON.stringify(draft);
	}

	function showError(message: string) {
		submitError = message;
		errorFor = JSON.stringify(draft);
	}

	let dictionarySeq = 0;
	function openDictionaries() {
		const mine = ++dictionarySeq;
		// The lists come first and the fields offer them at once; the counts (most used first) re-rank
		// «Комплектность» and «Состояние» when they come, or never (no right, no answer). Without the lists
		// the fields still take any text.
		void loadDictionaries(
			KINDS,
			RANKED,
			{ list: (k) => listDictionary(k), usage: dictionaryUsage },
			(lists) => {
				if (mine !== dictionarySeq) return;
				dictionaries = { ...dictionaries, ...lists };
			}
		);
		// Without them only «Не выбран» is offered.
		void listMasters().then(
			(list) => {
				if (mine !== dictionarySeq) return;
				masters = list;
				if (!canAssignMaster && !list.some((m) => m.active && m.id === draft.masterId)) {
					draft.masterId = null;
				}
			},
			() => {
				if (mine !== dictionarySeq) return;
				masters = 'failed';
			}
		);
	}

	$effect(() => {
		if (!intake.isOpen) return;
		const json = JSON.stringify(draft);
		untrack(() => {
			// An error of the server is about the old value: editing hides it.
			if (Object.keys(serverErrors).length > 0) serverErrors = {};
			if (submitError !== null && json !== errorFor) submitError = null;
			// Возврат к сохранённому значению отменяет и ещё не записанную правку.
			clearTimeout(saveTimer);
			saveTimer = json === written ? undefined : setTimeout(keep, PAUSE_MS);
		});
	});
	function flush() {
		if (saveTimer !== undefined) keep();
	}
	function cancelFlush() {
		clearTimeout(saveTimer);
		saveTimer = undefined;
		written = '';
	}
	function discard() {
		cancelFlush();
		if (storedKey(readStorage(INTAKE_DRAFT_KEY)) !== draft.key) return;
		// В oldValue соседняя вкладка должна получить принятый текст, даже если последней писала она.
		storeDraft(draft);
		removeStorage(INTAKE_DRAFT_KEY);
	}

	function onStorage(event: StorageEvent) {
		if (
			!intake.isOpen ||
			event.key !== INTAKE_DRAFT_KEY ||
			event.newValue !== null ||
			storedKey(event.oldValue) !== draft.key ||
			draft.attempt !== null ||
			draft.acceptedAs ||
			intake.submitting ||
			getToken() !== openingToken
		)
			return;
		const other = parseDraft(event.oldValue, app.settings, app.statuses);
		cancelFlush();
		settled.add(draft.key);
		if (JSON.stringify(draft) === opened || attemptOf(draft) === attemptOf(other)) {
			intake.close();
			toast.show({ message: t.closedElsewhere });
			return;
		}
		// Фото и опубликованный шаблон могли уже перейти к заказу в соседней вкладке.
		if (draft.checklist) {
			draft.checklist.photos = [];
			delete draft.checklist.published_template_id;
		}
		changeKey();
		keep();
		showError(t.changedElsewhere);
	}
	/**
	 * The answer to an order sent before Esc came when the sheet was closed, or closed and opened again.
	 * The very draft that was accepted goes, and the sheet with it. The same draft (its key) changed since
	 * then stays, marked as accepted: the sheet says so at every opening until «Отмена», «Принять» or
	 * another client. A draft begun meanwhile is left alone.
	 */
	function settleLate(sent: string, order: Order, replayed: boolean) {
		const open = intake.isOpen;
		const json = open ? JSON.stringify(draft) : readStorage(INTAKE_DRAFT_KEY);
		if (json === null) return;
		const now = parseDraft(json, app.settings, app.statuses);
		const before = parseDraft(sent, app.settings, app.statuses);
		const answer = lateAnswer(now, before, replayed ? order : null);
		if (answer === 'close') {
			discard();
			if (open) intake.close();
			return;
		}
		if (answer === 'other') return;
		const mark = { id: order.id, key: before.key, clientId: order.client_id };
		const attempt = (replayed ? before.attempt : null) ?? attemptOf(before);
		if (open) {
			draft.attempt = attempt;
			draft.acceptedAs = mark;
			// Its photos are the order's now.
			void media?.reload();
		} else storeDraft({ ...now, attempt, acceptedAs: mark });
	}
	$effect(() => {
		window.addEventListener('pagehide', flush);
		window.addEventListener('storage', onStorage);
		return () => {
			window.removeEventListener('pagehide', flush);
			window.removeEventListener('storage', onStorage);
			flush();
		};
	});

	/** Esc, ✕, an order of the right column: the sheet closes, the draft waits for the next opening. */
	function leave() {
		if (!intake.isOpen) return;
		flush();
		intake.close();
	}
	/**
	 * The draft goes, and its photos on the server once the uploads on their way are done. Without a
	 * connection the server removes them itself a day later.
	 */
	function cancel() {
		// Still waiting for its photos: the order is not sent.
		if (draft.key === sendingKey && intake.callOff()) sendingKey = null;
		if (photosMayBeOrders(draft)) settled.add(draft.key);
		release(draft.key);
		discard();
		intake.close();
	}

	/** Another client than the one an earlier «Принять» was for: a new order of the same form. */
	function chosen(client: Client) {
		if (startsAnotherOrder(draft, client)) renew();
		void focusField('deviceType');
	}
	function openOrder(id: number) {
		leave();
		void orderPanel.open(id);
	}
	// Первое заполнение пустого поля — один ввод, сколько бы букв ни набрал сотрудник.
	type DeviceField = 'deviceType' | 'brand' | 'model';
	let previousDevice: Pick<IntakeDraft, DeviceField>;
	function rememberDevice() {
		const { deviceType, brand, model } = draft;
		previousDevice = { deviceType, brand, model };
	}
	function editDevice(field: DeviceField, value: string) {
		draft[field] = value;
		checkTemplateDevice(draft, previousDevice);
	}
	function applyImei(brand: string, model: string) {
		if (!intake.isOpen || intake.formLocked || draft.device || draft.acceptedAs) return;
		draft.brand = brand;
		draft.model = model;
		checkTemplateDevice(draft, previousDevice);
		rememberDevice();
	}
	function selectDevice(device: DeviceSummary) {
		applyDevice(draft, device);
		checkTemplateDevice(draft, previousDevice);
		rememberDevice();
		keep();
		void focusField(missing[0] ?? 'malfunction');
	}
	function reuseDevice(order: Pick<OrderListItem, 'device_type' | 'brand' | 'model'>) {
		unlinkDevice(draft);
		draft.deviceType = order.device_type;
		draft.brand = order.brand;
		draft.model = order.model;
		checkTemplateDevice(draft, previousDevice);
		rememberDevice();
		void focusField(missing[0] ?? 'malfunction');
	}

	// Suggestions: the dictionary, then the values of past orders, asked a moment after the last key.
	const enabled = () => intake.isOpen;
	const types = createValueSuggestions({
		field: 'device_type',
		text: () => draft.deviceType,
		enabled
	});
	const brands = createValueSuggestions({ field: 'brand', text: () => draft.brand, enabled });
	const models = createValueSuggestions({
		field: 'model',
		text: () => draft.model,
		brand: () => draft.brand,
		enabled
	});
	const items = (values: string[]) => values.map((value) => ({ value }));
	const typeItems = $derived(items(mergeSuggestions(dictionaries.device_type, types.values)));
	const brandItems = $derived(items(mergeSuggestions(dictionaries.brand, brands.values)));
	const modelItems = $derived(items(models.values));
	const colorItems = $derived(items(dictionaries.color));
	const canPrepay = $derived(app.can('cash') && !draft.device?.warranty);
	const canAssignMaster = $derived(app.can('order_master_assign'));
	const masterOptions = $derived(
		canAssignMaster || (!Array.isArray(masters) && draft.masterId !== null)
			? { items: masterChoices(masters, draft.masterId), disabled: false }
			: orderMasterChoices(masters, canAssignMaster, app.me.user_id)
	);
	// Values of the draft stay in the lists even when the dictionary no longer has them.
	const completeness = $derived(mergeSuggestions(dictionaries.completeness, draft.completeness));
	const condition = $derived(mergeSuggestions(dictionaries.condition, draft.condition));
	const clientParts = $derived([
		{ value: '', label: ru.order.unspecifiedPart },
		...mergeSuggestions(dictionaries.client_part, draft.clientPart ? [draft.clientPart] : []).map(
			(value) => ({ value, label: value })
		)
	]);
	const frequent = $derived(
		mergeSuggestions(dictionaries.malfunction.slice(0, FREQUENT), draft.malfunctionChips)
	);
	const selectedFrequent = $derived(selectedMalfunctions(draft.malfunction, frequent));
	function focusMalfunction() {
		// При переходе с клавиатуры нет клика за пределами подсказок устройства.
		// Закрываем их, чтобы они не перекрывали описание и кнопки приёма.
		layers.dismissPopups();
		showFrequent = true;
	}
	function editMalfunction(text: string) {
		draft.malfunction = text;
		draft.malfunctionChips = selectedMalfunctions(text, frequent);
	}
	function chooseMalfunctions(selected: string[]) {
		draft.malfunction = updateMalfunctionChips(draft.malfunction, selectedFrequent, selected);
		draft.malfunctionChips = selected;
	}
	const statusItems = $derived(
		intakeStatuses(app.statuses).map((s) => ({ value: s.id, label: s.name }))
	);

	/** A value typed of its own goes into the order, and into the dictionary when the user may fill it. */
	function remember(kind: Kind, value: string) {
		if (!app.can('settings_manage') && !app.can('orders_create')) return;
		// Not added to the dictionary: the value is in the order anyway.
		addDictionaryItem(kind, value).catch(() => {});
	}

	/** «intake_required_fields»: the server also wants the brand and the model. */
	const strict = $derived(app.settings.intake_required_fields);
	const missing = $derived(missingRequired(draft, strict, phoneDefault.country));
	const badPhone = $derived(phoneIssue(draft, phoneDefault.country));
	const wrong = $derived(MONEY_KEYS.filter((k) => wrongMoney[k]));
	const unadded = $derived(LIST_KEYS.filter((k) => pending[k].trim() !== ''));
	const required = (key: RequiredKey, text: string) =>
		attempted && missing.includes(key) ? text : undefined;
	const notAdded = (key: ListKey) =>
		attempted && unadded.includes(key) ? t.pendingChoice : undefined;
	const errors = $derived({
		...serverErrors,
		contact: serverErrors.contact ?? required('contact', t.contactRequired),
		deviceType: serverErrors.deviceType ?? required('deviceType', t.deviceTypeRequired),
		brand: serverErrors.brand ?? required('brand', t.brandRequired),
		model: serverErrors.model ?? required('model', t.modelRequired),
		malfunction: serverErrors.malfunction ?? required('malfunction', t.malfunctionRequired),
		completeness: notAdded('completeness'),
		condition: notAdded('condition')
	});

	/** The order belongs to the point of the top bar, otherwise to the default one of the settings. */
	const point = $derived(app.point ?? app.settings.default_service_point_id);

	async function focusField(key: FieldKey | MoneyKey) {
		await tick();
		document.getElementById(FIELDS[key])?.focus();
	}

	/** Обе кнопки отправляют один и тот же заказ. Продолжить можно только в отправившей его форме. */
	async function accept(after: 'close' | 'next' = 'close', action: IntakeAction = 'default') {
		if (!formElement || !layers.takesInput(formElement)) return;
		// В раскрытом выборе обе комбинации с Enter подтверждают только дату.
		if (editingDate) return applyDate(dateValue);
		if (intake.submitting) return;
		if (badPhone) {
			attempted = true;
			await tick();
			document
				.getElementById(badPhone.index ? 'intake-phone-' + badPhone.index : PHONE_ID)
				?.focus();
			return;
		}
		if (checkingSource) {
			attempted = true;
			document.getElementById('intake-device-choice')?.scrollIntoView?.({ block: 'center' });
			return;
		}
		if (draft.device && draft.needsSource) {
			showError('Выберите исходный заказ для этого обращения');
			document.getElementById('intake-device-source')?.focus();
			return;
		}
		if (draft.device && draft.openDeviceOrder && !draft.device.confirm_open) {
			const number = deviceChoice?.ownOpenOrder(draft.openDeviceOrder)
				? ` № ${draft.openDeviceOrder}`
				: '';
			showError(`Подтвердите новый приём. По этому устройству открыт заказ${number}`);
			return;
		}
		if (
			draft.device?.warranty &&
			(!draft.device.related_order_id || !draft.malfunction.trim() || draft.prepayment)
		) {
			showError('Укажите исходный заказ и жалобу. Проверка гарантии оформляется без предоплаты.');
			return;
		}
		if (draft.prepayment && !paymentTime(draft.paymentTime)) {
			void focusField('paymentTime');
			return;
		}
		if (missing.length > 0 || wrong.length > 0 || unadded.length > 0) {
			attempted = true;
			// The first field to fix, in the order of the form.
			const blocking: FieldKey[] = [...missing, ...wrong, ...unadded];
			const first = (Object.keys(FIELDS) as FieldKey[]).find((k) => blocking.includes(k));
			if (first) void focusField(first);
			return;
		}
		submitError = null;
		serverErrors = {};
		// What is sent is what this device keeps: Esc right now leaves the same draft.
		prepareTemplatePublication(draft, app.can('settings_manage'));
		if (finishClientName(draft) || draft.checklist) keep();
		else flush();
		const sent = JSON.stringify(draft);
		const form = $state.snapshot(draft);
		const request = toNewOrder(form, point, app.cashSupported, app.serialKindSupported);
		const epoch = sessionEpoch();
		// Пока сохраняется этот заказ, сотрудник уже может открыть приём следующего.
		const captured = thermal
			? {
					...thermal,
					copies: printSettings.labelCopies,
					automatic: thermal.automatic && stickerOverride === undefined
				}
			: null;
		const job = intakePrintJob(
			{ act: printSettings.onIntake.act, sticker },
			action,
			!!form.device?.warranty,
			printChecklist && !!form.checklist
		);
		const templateChange = app.can('settings_manage') ? form.templateChange : null;
		const photos = media;
		// Ждём отправку файлов и отложенные удаления, в том числе при немедленном приёме после QR.
		// The form is inert until the answer (`intake.formLocked`): the field it was sent from loses focus.
		const from = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		continuing = after === 'next';
		// A deletion the server refused stops the order: its photo is back on the sheet, the user decides.
		let deleteFailed = false;
		sendingKey = form.key;
		let answer;
		try {
			answer = await intake.submit((signal) => createOrder(request, signal), {
				ready:
					photos === null
						? undefined
						: async () => {
								const deleted = await photos.prepareIntake();
								deleteFailed = !deleted;
								return deleted;
							}
			});
		} finally {
			sendingKey = null;
		}
		void refocus(from);
		if (answer === null) {
			if (deleteFailed && intake.isOpen) showError(t.photoDeleteFailed);
			return;
		}
		if (!answer.ok) {
			refused(answer.error, answer.current, answer.timedOut, form);
			return;
		}
		const { order, replayed } = answer.value;
		// При обрыве с неполным JSON успешный статус ещё не даёт прочитать заказ.
		if (!order?.id) {
			refused(null, answer.current, false, form);
			return;
		}
		const replayedOrder = replayed ? order : null;
		const id = order.id;
		const message = replayed ? t.alreadyAccepted(id) : t.accepted(id);
		// The photos of the draft went with the order.
		settled.add(form.key);
		emitOrderChanged(order, 'created');
		if (
			templateChange?.enabled &&
			epoch === sessionEpoch() &&
			acceptedAnswer(form, replayedOrder) === 'close'
		) {
			// Не задерживаем следующий приём и печать. Ошибка шаблона не отменяет созданный заказ.
			void saveIntakeTemplate(order, templateChange, replayed ? request : undefined).then(
				(name) => {
					if (name && epoch === sessionEpoch())
						toast.show({ message: 'Шаблон «' + name + '» сохранён', tone: 'success' });
				},
				(error: unknown) => {
					if (epoch !== sessionEpoch()) return;
					const reason =
						error instanceof Error && !(error instanceof ApiError)
							? error.message
							: errorReason(error);
					toast.show({
						message: 'Заказ № ' + id + ' принят. Не удалось сохранить шаблон. ' + reason,
						tone: 'danger',
						action: { label: t.open, run: () => void orderPanel.open(id) }
					});
				}
			);
		}
		let sheet: 'close' | 'other' | 'next' = 'close';
		if (!answer.current) {
			settleLate(sent, order, replayed);
		} else if (draft.key !== form.key) {
			// Another order is typed meanwhile (another client): it stays, the toast tells about this one.
			sheet = 'other';
		} else if (acceptedAnswer(draft, replayedOrder) === 'keep') {
			// The order an earlier attempt made: the changes since are not in it, the sheet says so. Nothing
			// is printed: the paper would lack them (the order's «Печать» prints it once they are in).
			draft.acceptedAs = { id: order.id, key: form.key, clientId: order.client_id };
			return;
		} else if (after === 'next') {
			sheet = 'next';
			previous = { id, clientId: order.client_id, message };
			discard();
			startDraft({ ...emptyDraft(app.settings, app.statuses), clientId: order.client_id });
			keep();
			// Предпросмотр запомнит это поле и вернёт в него фокус после печати.
			await focusField('deviceType');
		} else {
			discard();
			intake.close();
		}
		if (sheet !== 'next') {
			await tick();
			toast.show({
				message,
				tone: 'success',
				action: { label: t.open, run: () => void orderPanel.open(id) }
			});
		}
		// Ошибка печати не отменяет созданный заказ.
		const printing = intakePrintOptions(printSheet(answer.current, sheet, intake.isOpen), replayed);
		if (printing !== null) {
			void printDocuments(
				job.documents,
				{ orderId: id, intakeCopies: job.intakeCopies },
				{ ...printing, thermal: captured }
			).then(() => {
				if (job.checklist && !printing.noPreview && order.checklist)
					openPreview('intake_act', { orderId: id, checklist: 'intake' }, undefined, 1);
			});
		}
	}

	/** Focus lost while the form was inert goes back where it was, if the sheet is still open. */
	async function refocus(el: HTMLElement | null) {
		await tick();
		if (!intake.isOpen || el === null || !el.isConnected) return;
		const now = document.activeElement;
		if (now === null || now === document.body || now === el.closest('[role="dialog"]'))
			el.focus({ preventScroll: true });
	}

	const lowerFirst = (text: string) => text.charAt(0).toLowerCase() + text.slice(1);

	/**
	 * Errors of the fields go to the fields; anything else (no connection) above «Принять». An answer
	 * about an earlier opening only says why, above «Принять» or in a toast once the sheet is closed.
	 */
	function refused(e: unknown, current: boolean, timedOut: boolean, form: IntakeDraft) {
		const retry = continuing ? t.nextDevice : t.accept;
		if (
			current &&
			form.device &&
			draft.key === form.key &&
			e instanceof ApiError &&
			e.code === 'conflict'
		) {
			// Перечитаем только историю. Версию привязки и повторную отправку подтверждает сотрудник.
			deviceRevision++;
			showError(
				'Заказ не создан. Сведения об устройстве изменились. Сверьте привязку в разделе «Устройство».'
			);
			document.getElementById('intake-device-choice')?.scrollIntoView({ block: 'center' });
			return;
		}
		// Прокси или чтение тела ответа могут дать сбой после создания заказа.
		const uncertain = timedOut || uncertainWrite(e);
		if (uncertain) unanswered(form);
		if (uncertain || !current) {
			const message = uncertain
				? t.noAnswer(retry, e instanceof ApiError ? lowerFirst(errorMessage(e)) : undefined)
				: t.failed(lowerFirst(errorMessage(e)), retry);
			// Closed while it was on its way: the draft waits, the toast says why.
			if (intake.isOpen) showError(message);
			else toast.show({ message, tone: 'danger' });
			return;
		}
		const fields = e instanceof ApiError && e.code === 'validation' ? (e.body?.fields ?? []) : [];
		// The key of this attempt belongs to an order deleted since: the next «Принять» is a new attempt.
		if (fields.some((f) => f.field === 'request_key')) renew();
		const found: Partial<Record<FieldKey, string>> = {};
		const other: string[] = [];
		for (const f of fields) {
			const key = SERVER_FIELDS[f.field];
			if (key === undefined) other.push(f.message);
			else found[key] ??= f.message;
		}
		serverErrors = found;
		const first = (Object.keys(FIELDS) as FieldKey[]).find((k) => found[k] !== undefined);
		if (first) void focusField(first);
		if (other.length > 0 || fields.length === 0) {
			const message = other.length > 0 ? other.join('; ') : errorMessage(e);
			showError(t.failed(lowerFirst(message), retry));
		}
	}

	$effect(() => {
		if (!intake.isOpen) return;
		const finish = submitShortcut(() => void accept());
		const next = registerHotkey(
			NEXT_SHORTCUT,
			(e) => {
				if (!e.repeat) void accept('next');
			},
			// Пока открыт список, выбор может быть ещё не подтверждён.
			{ allowInFields: true, allowWithOverlay: true, when: () => layers.topKind !== 'popup' }
		);
		return () => {
			finish();
			next();
		};
	});
</script>

{#snippet fields()}
	<div class="layout" inert={editingDate}>
		<div class="form" bind:this={formElement} inert={intake.formLocked}>
			<Card padding="sm"
				><div class="client-step">
					<ClientStep
						bind:draft
						missingContact={missing.includes('contact')}
						defaultCountry={phoneDefault.country}
						onaddphone={() => void phoneDefault.refresh()}
						phoneError={attempted || !phoneDefault.country ? badPhone : undefined}
						sources={dictionaries.client_source}
						{errors}
						onchosen={chosen}
					/>
					{#if app.settings.show_partner_order_number !== false}
						{#if partnerOpen}
							<TextInput
								label={ru.order.partnerNumber}
								placeholder={ru.order.partnerPlaceholder}
								hint={ru.order.partnerHint}
								autocomplete="off"
								bind:ref={partnerInput}
								bind:value={draft.partnerOrderNumber}
							>
								{#snippet suffix()}
									{#if !draft.partnerOrderNumber.trim()}
										<IconButton
											size="sm"
											icon={ChevronUp}
											label={ru.order.hidePartnerNumber}
											onclick={() => (partnerOpen = false)}
										/>
									{/if}
								{/snippet}
							</TextInput>
						{:else}
							<div class="partner-add">
								<Button size="sm" variant="ghost" icon={Plus} onclick={openPartner}>
									{ru.order.partnerNumber}
								</Button>
							</div>
						{/if}
					{:else if draft.partnerOrderNumber.trim()}
						<span class="partner-saved"
							>{ru.order.partnerOrder(draft.partnerOrderNumber.trim())}</span
						>
					{/if}
				</div>
			</Card>
			<Card padding="sm"
				><Section title={t.device} icon={Monitor} region>
					{#snippet actions()}
						{#if media}
							<ChecklistButton
								{media}
								draft={draft.checklist}
								templateChange={draft.templateChange}
								device={draft.deviceType}
								brand={draft.brand}
								model={draft.model}
								locked={intake.submitting || draft.acceptedAs !== null}
								uploadsBlocked={photosBlocked() ?? undefined}
								onadd={keep}
								ondraft={(value, change) => {
									draft.checklist = value;
									draft.templateChange = change;
									rememberDevice();
									if (!value) printChecklist = false;
									keep();
								}}
							/>
						{/if}
					{/snippet}
					{#if draft.device}<DeviceChoice
							bind:this={deviceChoice}
							bind:draft
							revision={deviceRevision}
							onopen={openOrder}
						/>{/if}
					<div class="grid three names">
						<Combobox
							id={FIELDS.deviceType}
							label={t.deviceType}
							placeholder={errors.deviceType ? undefined : t.deviceTypeRequired}
							required
							missing={missing.includes('deviceType')}
							items={typeItems}
							bind:value={() => draft.deviceType, (v) => editDevice('deviceType', v)}
							onblur={rememberDevice}
							onselect={rememberDevice}
							error={errors.deviceType}
						/>
						<Combobox
							id={FIELDS.brand}
							label={t.brand}
							placeholder={strict && !errors.brand ? t.brandRequired : undefined}
							required={strict}
							missing={missing.includes('brand')}
							items={brandItems}
							bind:value={() => draft.brand, (v) => editDevice('brand', v)}
							onblur={rememberDevice}
							onselect={rememberDevice}
							error={errors.brand}
						/>
						<Combobox
							id={FIELDS.model}
							label={t.model}
							placeholder={strict && !errors.model ? t.modelRequired : undefined}
							required={strict}
							missing={missing.includes('model')}
							items={modelItems}
							bind:value={() => draft.model, (v) => editDevice('model', v)}
							onblur={rememberDevice}
							onselect={rememberDevice}
							error={errors.model}
						/>
					</div>
					{#if draft.templateChange && hasTemplateChanges(draft.templateChange, draft.checklist?.template) && app.can('settings_manage') && !draft.acceptedAs}
						<Checkbox
							label={templateChangeLabel(
								draft.templateChange.source,
								modelDevice(draft.deviceType, draft.brand, draft.model)
							)}
							hint={draft.templateChange.deviceChanged
								? t.templateDeviceChanged
								: 'Для всей мастерской. Отметки, комментарии и фото останутся в заказе.'}
							bind:checked={
								() => !!draft.templateChange?.enabled,
								(enabled) => {
									if (draft.templateChange)
										draft.templateChange = { source: draft.templateChange.source, enabled };
								}
							}
						/>
					{/if}
					{#if intake.isOpen && draft.model.trim() && app.can('stock_view')}
						<CompatibleParts brand={draft.brand} model={draft.model} />
					{/if}
					<!-- Two by two: «Графический ключ» beside «Пароль», no field alone on a row. -->
					<div class="grid two">
						<Combobox label={t.color} items={colorItems} bind:value={draft.color} />
						{#key draft.key}
							<ImeiField
								bind:value={draft.serial}
								bind:kind={draft.serialKind}
								brand={draft.brand}
								model={draft.model}
								active={intake.isOpen && !intake.formLocked && app.can('orders_create')}
								linked={!!draft.device || !!draft.acceptedAs}
								onapply={applyImei}
							/>
						{/key}
						<TextInput
							label={t.password}
							autocomplete="off"
							autocapitalize="off"
							autocorrect="off"
							spellcheck={false}
							bind:value={draft.password}
						/>
						<PatternField
							label={t.pattern}
							help={ru.help.intake.pattern}
							value={draft.pattern}
							onchange={(v) => (draft.pattern = v)}
						/>
					</div>
					<div class="grid two">
						<MultiCombobox
							id={FIELDS.completeness}
							label={t.completeness}
							help={ru.help.intake.completeness}
							placeholder={t.pickOrType}
							options={completeness}
							allowCustom
							bind:selected={draft.completeness}
							bind:pending={pending.completeness}
							error={errors.completeness}
							oncreate={(v) => remember('completeness', v)}
						/>
						<MultiCombobox
							id={FIELDS.condition}
							label={t.condition}
							help={ru.help.intake.condition}
							placeholder={t.pickOrType}
							options={condition}
							allowCustom
							bind:selected={draft.condition}
							bind:pending={pending.condition}
							error={errors.condition}
							oncreate={(v) => remember('condition', v)}
						/>
					</div>
					<Checkbox
						label={ru.order.fromClient}
						bind:checked={
							() => draft.clientPart !== null, (checked) => (draft.clientPart = checked ? '' : null)
						}
					/>
					{#if draft.clientPart !== null}
						<Select
							label={ru.order.clientPart}
							items={clientParts}
							bind:value={() => draft.clientPart, (value) => (draft.clientPart = value ?? '')}
						/>
					{/if}
				</Section>
			</Card>
			<Card padding="sm"
				><Section title={ru.order.repair} icon={Wrench} region>
					<div onfocusin={focusMalfunction}>
						<Textarea
							id={FIELDS.malfunction}
							label={t.malfunction}
							placeholder={t.malfunctionHint}
							focusShortcut={workspaceKeys.value.malfunction}
							required
							missing={missing.includes('malfunction')}
							bind:value={() => draft.malfunction, editMalfunction}
							error={errors.malfunction}
						/>
					</div>
					{#if showFrequent && frequent.length > 0}
						<div class="frequent">
							<div>
								<ChipGroup
									label={t.frequent}
									help={ru.help.intake.frequent}
									options={frequent}
									bind:selected={() => selectedFrequent, chooseMalfunctions}
								/>
							</div>
						</div>{/if}
					<div class="grid two">
						<Select
							label={t.master}
							items={masterOptions.items}
							disabled={masterOptions.disabled}
							bind:value={() => masterValue(draft.masterId), (v) => (draft.masterId = masterOf(v))}
						/>
						{#if draft.device?.warranty}
							<span>{ru.devices.pending}</span>
						{:else}
							<Select
								id={FIELDS.status}
								label={t.status}
								help={ru.help.intake.status}
								items={statusItems}
								bind:value={draft.statusId}
								error={errors.status}
							/>
						{/if}
					</div>
				</Section></Card
			>
			{#if media}
				<IntakePhotos
					used={draft.checklist?.photos.map((p) => p.attachment_id) ?? []}
					{media}
					locked={editingDate || intake.submitting || photoLock(draft) !== null}
					reason={photoLock(draft)}
					onadd={keep}
				/>
			{/if}

			<Card padding="sm">
				<Section title={ru.order.money} icon={Wallet} region>
					<div class="grid" class:three={canPrepay} class:two={!canPrepay}>
						{#each MONEY_KEYS as key (key)}
							{#if key !== 'prepayment' || canPrepay}
								<MoneyInput
									id={MONEY_FIELDS[key].id}
									label={MONEY_FIELDS[key].label}
									help={MONEY_FIELDS[key].help}
									bind:value={
										() => draft[key],
										(value) => {
											if (key === 'prepayment' && !draft.prepayment && value && !draft.paymentTime)
												draft.paymentTime = suggestPaymentTime(draft, serverClock.now());
											draft[key] = value;
										}
									}
									bind:invalid={wrongMoney[key]}
									error={errors[key]}
								/>
							{/if}
						{/each}
					</div>
					{#if app.can('cash') && draft.prepayment}
						{#if received}
							<span class="payment-date num">{t.paymentDate(formatDay(received))}</span>
						{/if}
						<PaymentFields
							id={FIELDS.paymentTime}
							bind:method={draft.paymentMethod}
							bind:time={
								() => draft.paymentTime,
								(value) => {
									if (value !== draft.paymentTime) draft.paymentTimeEdited = true;
									draft.paymentTime = value;
								}
							}
							disabled={intake.submitting}
							error={errors.paymentTime}
						/>
						<PaymentPoint
							bind:point={draft.paymentPointId}
							fallback={point}
							disabled={intake.submitting}
						/>
					{/if}
				</Section></Card
			>
			<Card padding="sm"
				><Section title={ru.order.service} icon={NotebookPen} region>
					<Textarea label={t.comment} bind:value={draft.comment} />
				</Section></Card
			>
		</div>

		<IntakeAside
			{missing}
			phoneError={badPhone && !missing.includes('contact') ? t.checkPhone : undefined}
			wrong={wrong.map((k) => MONEY_FIELDS[k].label)}
			clientId={draft.clientId}
			serial={draft.serial}
			serialKind={app.serialKindSupported ? draft.serialKind : null}
			locked={intake.formLocked}
			onopen={openOrder}
			onreuse={reuseDevice}
			onpick={selectDevice}
			selected={draft.device?.device_id}
			needsSource={draft.needsSource || checkingSource}
			needsConfirmation={!!draft.openDeviceOrder && !draft.device?.confirm_open}
		/>
	</div>
{/snippet}

<Sheet
	bind:open={
		() => intake.isOpen,
		(v) => {
			if (!v) leave();
		}
	}
	title={t.title}
	onclose={leave}
>
	{#snippet header()}
		{#if canEditDate}
			<button
				type="button"
				class="date-trigger"
				class:manual={!!received}
				id={FIELDS.receivedAt}
				bind:this={dateTrigger}
				aria-label={t.editReceivedAt}
				aria-describedby="intake-date-value"
				aria-expanded={editingDate}
				aria-controls={editingDate ? 'intake-date-editor' : undefined}
				disabled={intake.formLocked}
				onclick={toggleDate}
				onkeydown={(event) => {
					// После «Применить» фокус здесь. Удержание Ctrl/⌘+Enter не принимает заказ.
					if (event.key === 'Enter' && event.repeat) {
						event.preventDefault();
						event.stopPropagation();
					}
				}}
			>
				<CalendarClock size={16} aria-hidden="true" />
				<span>{ru.order.dates.received}</span>
				<strong id="intake-date-value" class="num" aria-live="polite">
					{received ? `${formatDay(received)} ${formatTime(received)}` : t.now}
				</strong>
				<Pencil size={14} aria-hidden="true" />
			</button>
			{#if errors.receivedAt}<span class="date-error" role="alert">{errors.receivedAt}</span>{/if}
		{/if}
		{#if previous && previous.clientId === draft.clientId}
			{@const accepted = previous}
			<div class="accepted" role="status">
				<CircleCheck size={16} aria-hidden="true" />
				{accepted.message}
				<Button size="sm" variant="ghost" onclick={() => openOrder(accepted.id)}>{t.open}</Button>
			</div>
		{/if}
	{/snippet}

	{#if editingDate && canEditDate}
		<div
			class="date-editor"
			id="intake-date-editor"
			role="region"
			aria-label={t.editReceivedAt}
			tabindex="-1"
			{@attach dateKeys}
		>
			<OrderDateTime
				label={ru.order.dates.received}
				bind:value={dateValue}
				bind:invalid={invalidDate}
				disabled={intake.formLocked}
			/>
			<div class="date-hint">
				<Info size={16} aria-hidden="true" />
				{t.receivedAtHint}
			</div>
			<div class="actions date-actions">
				<Button
					variant="ghost"
					icon={History}
					aria-label={t.resetReceivedAt}
					onclick={() => applyDate(null)}>{t.now}</Button
				>
				<Button onclick={closeDate}>{t.cancel}</Button>
				<Button variant="primary" disabled={invalidDate} onclick={() => applyDate(dateValue)}
					>{t.apply}</Button
				>
			</div>
		</div>
	{/if}

	<!-- Сбрасываем внутреннее состояние полей, обновляем историю клиента. -->
	{#key draft}
		{@render fields()}
	{/key}

	{#snippet footer()}
		{#if attempted && checkingSource}
			<p class="failed" role="alert">Проверьте исходный заказ в истории устройства</p>
		{/if}
		{#if submitError}<p class="failed" role="alert">{submitError}</p>{/if}
		{#if draft.acceptedAs !== null}
			{@const id = draft.acceptedAs.id}
			<p class="note" role="status">
				{t.acceptedMeanwhile(id)}
				<Button size="sm" variant="ghost" onclick={() => openOrder(id)}>{t.open}</Button>
			</p>
		{/if}
		{#if !app.me.open_mode}<span class="receiver">{t.receiver(app.me.name)}</span>{/if}
		{#if intake.uploading}
			<span class="sending" role="status">{t.uploadingPhotos}</span>
		{:else if intake.submitting}
			<span class="sending" role="status">{t.accepting}</span>
		{/if}
		<!-- The order on its way cannot be called back: «Отмена» waits for its answer. While it waits for
		     its photos it has not gone yet. -->
		<div class="actions" class:compact={display.value.layoutWidth < 320}>
			<Button disabled={intake.submitting && !intake.uploading} onclick={cancel}>{t.cancel}</Button>
			<Button
				icon={display.phone ? undefined : Plus}
				title={`${t.nextDeviceHint} (${nextHint.title})`}
				aria-keyshortcuts={nextHint['aria-keyshortcuts']}
				disabled={intake.submitting}
				busy={intake.submitting && continuing}
				onclick={() => void accept('next')}>{t.nextDevice}</Button
			>
			<div class="accept-group">
				<Button
					variant="primary"
					title={acceptHint}
					shortcut={display.phone ? undefined : 'Mod+Enter'}
					disabled={intake.submitting}
					busy={intake.submitting && !continuing}
					onclick={() => void accept()}>{t.accept}</Button
				>
				<DropdownMenu items={printItems} label={t.options} submitWithForm>
					{#snippet trigger(props)}
						<Button
							{...props}
							aria-label={t.options}
							title={t.options}
							icon={ChevronDown}
							variant="primary"
							disabled={intake.submitting}
						/>
					{/snippet}
				</DropdownMenu>
			</div>
		</div>
	{/snippet}
</Sheet>

<style>
	:global(.mw-dialog-head):has(.date-trigger) {
		flex-flow: row wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
	}
	.date-trigger {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		max-width: 100%;
		min-height: var(--control-md);
		padding: var(--space-1) var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--surface-3);
		color: var(--text-2);
		font: inherit;
		cursor: pointer;
	}
	.date-trigger.manual,
	.date-trigger[aria-expanded='true'] {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.date-trigger:hover:not(:disabled) {
		border-color: var(--accent);
	}
	.date-trigger strong {
		color: var(--accent-text);
		font-weight: 550;
	}
	.date-trigger :global(svg:last-child),
	.date-hint :global(svg) {
		flex: none;
		color: var(--accent-text);
	}
	.date-trigger:disabled {
		cursor: not-allowed;
	}
	.date-error {
		flex-basis: 100%;
		color: var(--danger-text);
	}
	/* Окно выбора прокручивается вместе с формой, в том числе над экранной клавиатурой. */
	.date-editor {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		margin-block-end: var(--space-4);
		padding-block: var(--space-4);
		border-block: 1px solid var(--border);
		outline: none;
	}
	:global(.mw-dialog-body):has(.date-editor) + :global(.mw-dialog-foot) {
		display: none;
	}
	.date-hint {
		display: flex;
		gap: var(--space-2);
		color: var(--text-2);
	}
	.date-hint :global(svg) {
		margin-top: var(--space-0-5);
	}
	.date-actions :global(.btn.ghost) {
		margin-inline-end: auto;
		padding-inline-start: var(--space-1);
		color: var(--accent-text);
	}
	.payment-date {
		color: var(--text-2);
	}
	:global([data-width='xs'] .mw-dialog-head):has(.date-trigger) {
		flex-direction: column;
		align-items: flex-start;
	}
	:global([data-width='xs']) .date-trigger {
		gap: var(--space-1-5);
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) .date-trigger.manual span {
		display: none;
	}
	:global([data-width='xs']) .date-actions :global(.btn) {
		padding-inline: var(--space-1-5);
	}

	.layout {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(14rem, 18rem);
		align-items: start;
		gap: var(--space-5);
	}
	.form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.frequent {
		display: grid;
		animation: reveal var(--duration-normal) var(--ease-out);
	}
	.frequent > div {
		min-height: 0;
	}
	@keyframes reveal {
		from {
			grid-template-rows: 0fr;
			opacity: 0;
			overflow: clip;
		}
		to {
			grid-template-rows: 1fr;
			opacity: 1;
			overflow: clip;
		}
	}
	.client-step {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	.partner-saved {
		color: var(--info-text);
		overflow-wrap: anywhere;
	}
	.partner-add :global(.btn) {
		color: var(--accent-text);
		padding-inline: 0;
	}
	.grid {
		display: grid;
		gap: var(--space-3);
	}
	.grid.three {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	.grid.two {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	/* The type, the brand and the model: one row of three while there is room, the rest of the device
	   two by two under them. */
	.grid.names + .grid {
		margin-top: calc(var(--space-3) - var(--space-2));
	}
	.failed,
	.note {
		flex: 1 0 100%;
		margin: 0;
		text-align: end;
	}
	.failed {
		color: var(--danger-text);
	}
	.sending {
		color: var(--text-3);
	}
	.accepted,
	.actions {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.accepted {
		color: var(--success-text);
	}
	.actions {
		justify-content: flex-end;
	}
	.accept-group {
		display: inline-flex;
	}
	.accept-group :global(.btn:first-child) {
		border-start-end-radius: 0;
		border-end-end-radius: 0;
	}
	.accept-group :global(.btn:last-child) {
		border-start-start-radius: 0;
		border-end-start-radius: 0;
		min-width: var(--control-md);
		padding-inline: var(--space-2);
		border-inline-start-color: var(--accent-active);
	}
	.accept-group :global(.btn:focus-visible) {
		z-index: 1;
	}
	:global([data-width='xs']) .actions:not(.date-actions) {
		width: 100%;
		gap: var(--space-1);
	}
	:global([data-width='xs']) .actions:not(.date-actions) :global(.btn) {
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) .actions.compact > :global(.btn) {
		padding-inline: var(--space-1);
	}
	.receiver {
		margin-inline-end: auto;
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
	:global(:is([data-width='xs'], [data-width='sm'])) .layout {
		grid-template-columns: minmax(0, 1fr);
	}
	:global(:is([data-width='xs'], [data-width='sm'])) .grid.three {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	:global([data-width='sm']) .grid.three.names {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	:global([data-width='xs']) :is(.grid.three, .grid.two) {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
