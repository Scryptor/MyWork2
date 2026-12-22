<!-- Добавление, копия и серия используют одну форму. Образец меняется только после ответа сервера. -->
<script lang="ts">
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import Copy from '@lucide/svelte/icons/copy';
	import CopyPlus from '@lucide/svelte/icons/copy-plus';
	import Info from '@lucide/svelte/icons/info';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { tick, untrack } from 'svelte';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import type { NewStockItem } from '$api/NewStockItem';
	import type { StockOffer } from '$api/StockOffer';
	import type { StockCategory } from '$api/StockCategory';
	import { ApiError, errorMessage, errorReason } from '#lib/api/client.js';
	import { listStockRacks } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { onSessionReset } from '#lib/app/session-reset.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { MAX_MONEY_KOPECKS, formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { sameValue } from '#lib/orders/merge.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import { paymentMethods } from '#lib/ui/payment-methods.js';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import {
		copyStockDraft,
		sameStockDescription,
		stockDescription,
		stockEntryErrors
	} from './entry.js';
	import { createEntryWrite } from './entry-write.svelte.js';
	import {
		generatedStockName,
		loadStockDictionaries,
		MAX_STOCK_QUANTITY,
		STOCK_FIELDS,
		stockFieldErrors
	} from './fields.js';
	import { cellOptions, pointName } from './places.js';
	import { offerDraft } from './catalog/offer-draft.js';
	import StockNameLookup from './catalog/StockNameLookup.svelte';
	import StockCompatibility from './StockCompatibility.svelte';
	import StockCategoryPicker from './StockCategoryPicker.svelte';

	let {
		open = $bindable(false),
		legacyPending = false,
		pendingImportId = null,
		onrefreshlegacy,
		oncheck,
		categories = [],
		categoryId = null,
		preferredPoint,
		seed,
		sourceId,
		offer,
		onopenitem,
		onshowdeleted,
		oncreated
	}: {
		open: boolean;
		legacyPending?: boolean;
		pendingImportId?: number | null;
		onrefreshlegacy?: () => Promise<void>;
		oncheck?: () => void;
		categories?: StockCategory[];
		categoryId?: number | null;
		/** null — явно выбрано «Без точки», undefined — все точки. */
		preferredPoint?: number | null;
		seed?: NewStockItem;
		sourceId?: number;
		offer?: StockOffer;
		onopenitem?: (id: number) => void;
		onshowdeleted?: (id: number) => void;
		oncreated: (result: { id: number }, again: boolean) => void;
	} = $props();

	const t = ru.stock;
	const text = t.entry;
	const empty = (categoryId: number | null = null): NewStockItem => ({
		name: '',
		category_id: categoryId,
		part_type: '',
		device_type: '',
		brand: '',
		model: '',
		compatibility: [],
		color: '',
		note: '',
		quantity: 0,
		price: 0,
		restock_threshold: 0,
		place: null
	});
	let selected = $state.raw<StockOffer | null>(null);
	let priceRevision = $state(0);
	let initial = empty();
	let initialPoint = 0;
	let form = $state(empty());
	let root = $state<HTMLFormElement>();
	let nameField = $state<HTMLInputElement | null>(null);
	let compatibility = $state<StockCompatibility>();
	let editingCompatibility = false;
	let serverErrors = $state<Record<string, string>>({});
	const textErrors = $derived(stockEntryErrors(form));
	let problem = $state('');
	let priceInvalid = $state(false);
	let quantityInvalid = $state(false);
	let thresholdInvalid = $state(false);
	let addedId = $state<number | null>(null);
	const catalog = $derived(app.stockCatalogSupported);
	const canBuy = $derived(
		app.stockEntryPurchaseSupported && app.can('cash_view') && app.can('cash_manage')
	);
	let paid = $state(false);
	let paymentMethod = $state<PaymentMethod>('cash');
	let purchaseNote = $state('');
	let enteredAmount = $state<number | null>();
	let amountInvalid = $state(false);
	const cost = $derived(form.quantity * form.price);
	// Фактическая сумма может отличаться от расчётной. Правки количества её не затирают.
	const amount = $derived(
		enteredAmount !== undefined
			? enteredAmount
			: !priceInvalid && !quantityInvalid && cost <= MAX_MONEY_KOPECKS
				? cost
				: null
	);
	const amountError = $derived(
		amountInvalid ? undefined : !amount ? 'Укажите сумму оплаты больше нуля' : undefined
	);
	const sampleId = $derived(addedId ?? (catalog ? sourceId : undefined));
	const copying = $derived(addedId === null && sampleId !== undefined);
	let writer = $state.raw<ReturnType<typeof createEntryWrite>>();
	let savingAgain = $state(false);
	let refreshing = $state(false);
	let acknowledged = $state<number | null>(null);
	// Успешная запись закрывает именно этот перенос, даже если обновление списка задержалось.
	let closedImport = $state<number | null>(null);
	const pending = $derived(catalog && pendingImportId !== closedImport ? pendingImportId : null);
	const busy = $derived(refreshing || !!writer?.busy);
	const uncertain = $derived(!!writer?.uncertain);
	const locked = $derived(busy || uncertain);
	let confirm = $state<'discard' | 'again' | 'finish' | null>(null);

	let dictionaries = $state.raw({
		part_type: [] as string[],
		device_type: [] as string[],
		brand: [] as string[],
		color: [] as string[]
	});
	let cells = $state.raw<ReturnType<typeof cellOptions>>([]);
	let racksFailed = $state(false);
	let rackRequest = 0;
	let cellText = $state('');
	const points = $derived(app.activePoints);
	let point = $state(0);
	const missingPoint = $derived(point !== 0 && !points.some((p) => p.id === point));
	const errors: Record<string, string> = $derived({
		...serverErrors,
		...textErrors,
		...(paid && !quantityInvalid && form.quantity === 0
			? { quantity: 'Укажите количество закупленных запчастей' }
			: {}),
		...(missingPoint ? { service_point_id: 'Выберите действующую точку' } : {})
	});
	const pointItems = $derived([
		...(missingPoint
			? [{ value: point, label: pointName(app.points, point), disabled: true }]
			: []),
		...points.map((p) => ({ value: p.id, label: p.name })),
		{ value: 0, label: pointName(points, null) }
	]);
	const items = (values: string[]) => values.map((value) => ({ value }));

	function setPaid(value: boolean) {
		paid = value;
		enteredAmount = undefined;
		amountInvalid = false;
		paymentMethod = 'cash';
		purchaseNote = '';
	}

	function reset(sample: NewStockItem, selectedPoint: number) {
		selected = null;
		setPaid(false);
		initial = copyStockDraft(sample);
		form = copyStockDraft(initial);
		initialPoint = selectedPoint;
		point = selectedPoint;
		cellText = '';
		editingCompatibility = false;
		serverErrors = {};
		problem = '';
		priceInvalid = quantityInvalid = thresholdInvalid = false;
		acknowledged = null;
		confirm = null;
	}

	async function loadRacks() {
		const request = ++rackRequest;
		racksFailed = false;
		try {
			const racks = await listStockRacks({});
			if (request !== rackRequest) return;
			cells = cellOptions(
				racks.filter(
					(r) => r.service_point_id === null || points.some((p) => p.id === r.service_point_id)
				),
				points
			);
		} catch {
			if (request === rackRequest) racksFailed = true;
		}
	}

	// Обновление дерева, точек и отложенного переноса не сбрасывает набранные значения.
	$effect(() => {
		if (!open) return;
		return untrack(() => {
			const session = createEntryWrite();
			writer = session;
			closedImport = null;
			addedId = null;
			refreshing = false;
			const suggested = preferredPoint === undefined ? app.point : preferredPoint;
			const selected =
				points.find((p) => p.id === suggested)?.id ??
				(preferredPoint === undefined && points.length === 1 ? points[0]!.id : 0);
			reset(catalog && seed ? seed : empty(categoryId), selected);
			if (catalog && offer?.link.kind === 'free' && !offer.hidden) {
				form = offerDraft(form, offer).draft;
				selectOffer(offer);
			}
			cells = [];
			let current = true;
			void loadStockDictionaries().then((lists) => {
				if (current) dictionaries = lists;
			});
			void loadRacks();
			const stop = onSessionReset(() => {
				session.dispose();
				open = false;
			});
			return () => {
				current = false;
				rackRequest++;
				session.dispose();
				stop();
			};
		});
	});

	$effect(() => {
		if (open)
			return submitShortcut(() => {
				if (!uncertain && !confirm && root && layers.takesInput(root)) void submit('finish');
			});
	});

	const generatedName = $derived(generatedStockName(form));

	function selectOffer(row: StockOffer | null) {
		selected = row;
		delete serverErrors.offer;
	}

	function takePrice(price: number) {
		form.price = price;
		priceInvalid = false;
		delete serverErrors.price;
		// Снимаем также ошибочный ввод с прежней суммой, в том числе при одинаковой цене.
		priceRevision++;
	}

	function leaveFor(action: ((id: number) => void) | undefined) {
		if (!action) return undefined;
		return (id: number) => {
			if (locked || !open) return;
			open = false;
			action(id);
		};
	}

	function close() {
		if (busy || confirm) return;
		if (uncertain) {
			oncheck?.();
			toast.show({ message: text.check });
		} else if (
			catalog &&
			(selected ||
				cellText ||
				point !== initialPoint ||
				paid ||
				priceInvalid ||
				quantityInvalid ||
				thresholdInvalid ||
				editingCompatibility ||
				!sameValue(initial, form))
		) {
			confirm = 'discard';
			return;
		}
		open = false;
	}

	async function focusProblem() {
		await tick();
		const target = root?.querySelector<HTMLElement>(
			'.problem, [aria-invalid="true"], button.invalid, .compatibility:has([role="alert"]) :is(input,button)'
		);
		target?.focus();
		target?.scrollIntoView?.({ block: 'nearest' });
	}

	async function submit(action: 'finish' | 'again' | 'retry', confirmed = false) {
		const session = writer;
		if (!open || !session || busy || confirm || uncertain !== (action === 'retry')) return;
		if (!session.active()) {
			open = false;
			return;
		}
		problem = '';
		serverErrors = {};
		layers.dismissPopups();
		if (!uncertain) {
			if (pending !== null && acknowledged !== pending) {
				root?.querySelector<HTMLInputElement>('input[type="checkbox"]')?.focus();
				return;
			}
			if (
				missingPoint ||
				(paid && (!canBuy || !form.quantity || amountInvalid || !amount)) ||
				compatibility?.commitPending() === false ||
				priceInvalid ||
				quantityInvalid ||
				thresholdInvalid ||
				Object.keys(textErrors).length
			) {
				await focusProblem();
				return;
			}
			if (!confirmed && sampleId !== undefined && sameStockDescription(form, initial)) {
				confirm = action === 'again' ? 'again' : 'finish';
				return;
			}
		}
		savingAgain = action === 'again';
		try {
			const place = cells.find((c) => c.value === cellText)?.ref ?? null;
			const saved =
				action === 'retry'
					? await session.retry()
					: await session.submit(
							{
								item: {
									...stockDescription(form),
									quantity: form.quantity,
									place,
									// Сервер сверит, что за время заполнения шкаф не перенесли на другую точку.
									...(place || point ? { service_point_id: point } : {})
								},
								...(paid
									? {
											purchase: {
												payment: { amount: amount ?? 0, method: paymentMethod },
												note: purchaseNote.trim()
											}
										}
									: {}),
								...(selected ? { offer: { id: selected.id, version: selected.version } } : {}),
								...(pending !== null ? { acknowledged_import_id: pending } : {})
							},
							savingAgain
						);
			if (!open || session !== writer) return;
			if (!saved) {
				if (!session.active()) open = false;
				return;
			}
			const { result, again, item } = saved;
			if (!again) open = false;
			else {
				addedId = result.id;
				if (acknowledged !== null) closedImport = acknowledged;
				reset(item, points.find((p) => p.id === item.service_point_id)?.id ?? 0);
			}
			oncreated(result, again);
			if (again) {
				await tick();
				const body = root?.closest('.mw-dialog-body');
				if (body) body.scrollTop = 0;
				nameField?.focus({ preventScroll: true });
				nameField?.select();
			}
		} catch (e) {
			if (!open || session !== writer || !session.active()) return;
			if (session.uncertain) {
				if (action === 'retry') problem = errorMessage(e);
			} else if (
				catalog &&
				e instanceof ApiError &&
				e.status === 422 &&
				e.code === 'validation' &&
				e.body?.fields?.some(
					(field) => field.field === 'acknowledged_import_id' && field.code === 'required'
				)
			) {
				acknowledged = null;
				closedImport = null;
				refreshing = true;
				await onrefreshlegacy?.();
				if (!open || writer !== session) return;
				refreshing = false;
				problem = text.changed;
			} else {
				serverErrors = stockFieldErrors(e);
				// Старый сервер указывает неизвестное поле только в тексте ошибки разбора JSON.
				if (
					form.compatibility.length &&
					e instanceof ApiError &&
					e.status === 400 &&
					e.code === 'bad_request' &&
					e.message.includes('unknown field `compatibility`')
				)
					serverErrors.compatibility = t.compatibility.updateServer;
				if (selected && serverErrors.offer) serverErrors.offer = t.catalog.changed;
				const unsupported =
					e instanceof ApiError &&
					e.body?.fields?.find(
						({ field }) =>
							!Object.hasOwn(STOCK_FIELDS, field) &&
							!(field === 'offer' && selected) &&
							!(field === 'place' && cells.length) &&
							field !== 'service_point_id'
					);
				if (unsupported) {
					problem =
						unsupported.field === 'request_key' && unsupported.code === 'duplicate'
							? t.catalog.unknownRequest
							: t.addFailed(unsupported.message || errorReason(e));
				} else if (Object.keys(serverErrors).length === 0) problem = t.addFailed(errorMessage(e));
			}
			await focusProblem();
		}
	}

	function decide() {
		const action = confirm;
		confirm = null;
		if (action === 'discard') open = false;
		else if (action) void submit(action, true);
	}
</script>

{#snippet againButton()}
	<Button
		class="again"
		aria-label={text.again}
		icon={CopyPlus}
		disabled={busy}
		busy={busy && savingAgain}
		onclick={() => void submit('again')}>{text.again}</Button
	>
{/snippet}

<Dialog
	bind:open={() => open, (v) => !v && close()}
	title={copying ? text.copyTitle : t.addTitle}
	detail={copying && sampleId !== undefined ? t.article(sampleId) : undefined}
	icon={copying ? Copy : CopyPlus}
	size="lg"
	dismissible={!locked}
>
	<form class="form" bind:this={root} onsubmit={(e) => e.preventDefault()}>
		{#if uncertain}
			<div class="problem" tabindex="-1">
				<Callout tone="warning">
					<div class="message"><TriangleAlert size={16} aria-hidden="true" />{text.uncertain}</div>
				</Callout>
			</div>
		{/if}
		{#if problem}
			<div class="problem" tabindex="-1">
				<Callout tone="danger">
					<div class="message"><TriangleAlert size={16} aria-hidden="true" />{problem}</div>
				</Callout>
			</div>
		{/if}
		{#if pending !== null}
			<Callout tone="warning">
				<div class="message"><TriangleAlert size={16} aria-hidden="true" />{text.pending}</div>
				<div class="consent">
					<Checkbox
						label={text.acknowledge}
						disabled={locked}
						bind:checked={
							() => acknowledged === pending, (v) => (acknowledged = v ? pending : null)
						}
					/>
				</div>
			</Callout>
		{:else if !catalog && legacyPending}
			<Callout tone="warning">
				<div class="message">
					<TriangleAlert size={16} aria-hidden="true" />{t.legacyAddWarning}
				</div>
			</Callout>
		{/if}
		{#if addedId !== null}
			<Callout tone="success">
				<strong class="message"
					><CircleCheck size={16} aria-hidden="true" />{text.added(addedId)}</strong
				>
			</Callout>
			<p class="hint">{text.nextHint}</p>
		{:else if copying}
			<Callout tone="info">
				<div class="message"><Info size={16} aria-hidden="true" />{text.copyHint}</div>
			</Callout>
		{/if}
		{#key addedId}
			{#if catalog}
				<StockNameLookup
					bind:form
					bind:ref={nameField}
					{locked}
					{priceInvalid}
					{selected}
					placeholder={generatedName}
					error={errors.name}
					offerError={errors.offer}
					onselect={selectOffer}
					onprice={takePrice}
					onopenitem={leaveFor(onopenitem)}
					onshowdeleted={leaveFor(onshowdeleted)}
				/>
			{:else}
				<TextInput
					label={STOCK_FIELDS.name}
					hint={t.nameHint}
					placeholder={generatedName}
					autocomplete="off"
					error={errors.name}
					disabled={locked}
					bind:ref={nameField}
					bind:value={form.name}
				/>
			{/if}
			<StockCategoryPicker
				{categories}
				bind:value={form.category_id}
				readonly={locked}
				error={errors.category_id}
			/>
			<div class="grid">
				<Combobox
					label={STOCK_FIELDS.part_type}
					items={items(dictionaries.part_type)}
					error={errors.part_type}
					disabled={locked}
					bind:value={form.part_type}
				/>
				<Combobox
					label={STOCK_FIELDS.device_type}
					items={items(dictionaries.device_type)}
					error={errors.device_type}
					disabled={locked}
					bind:value={form.device_type}
				/>
				<Combobox
					label={STOCK_FIELDS.brand}
					items={items(dictionaries.brand)}
					error={errors.brand}
					disabled={locked}
					bind:value={form.brand}
				/>
				<TextInput
					label={STOCK_FIELDS.model}
					autocomplete="off"
					error={errors.model}
					disabled={locked}
					bind:value={form.model}
				/>
				<Combobox
					label={STOCK_FIELDS.color}
					items={items(dictionaries.color)}
					error={errors.color}
					disabled={locked}
					bind:value={form.color}
				/>
				{#if points.length > 0 || missingPoint || errors.service_point_id}
					<Select
						label={t.map.rack.point}
						items={pointItems}
						error={errors.service_point_id}
						disabled={locked}
						bind:value={
							() => point,
							(value) => {
								if (value === null || value === point) return;
								point = value;
								delete serverErrors.service_point_id;
								cellText = '';
							}
						}
					/>
				{/if}
			</div>
			<div class="compatibility" oninput={() => (editingCompatibility = true)}>
				<StockCompatibility
					bind:this={compatibility}
					brand={form.brand}
					model={form.model}
					brands={dictionaries.brand}
					value={form.compatibility}
					error={errors.compatibility}
					readonly={locked}
					onchange={(v) => (form.compatibility = v)}
				/>
			</div>
			<div class="grid amounts">
				<QuantityInput
					max={MAX_STOCK_QUANTITY}
					label={STOCK_FIELDS.quantity}
					error={errors.quantity}
					strict
					disabled={locked}
					bind:invalid={quantityInvalid}
					bind:value={form.quantity}
				/>
				{#key priceRevision}
					<MoneyInput
						label={STOCK_FIELDS.price}
						nullable={false}
						error={errors.price}
						disabled={locked}
						bind:value={form.price as number | null}
						bind:invalid={priceInvalid}
					/>
				{/key}
				<QuantityInput
					label={STOCK_FIELDS.restock_threshold}
					max={MAX_STOCK_QUANTITY}
					help={ru.help.stock.threshold}
					error={errors.restock_threshold}
					strict
					disabled={locked}
					bind:invalid={thresholdInvalid}
					bind:value={form.restock_threshold}
				/>
			</div>
			{#if !quantityInvalid && !thresholdInvalid && form.restock_threshold > form.quantity}
				<Callout tone="warning">
					<div class="message">
						<TriangleAlert size={16} aria-hidden="true" />
						<div>
							{text.restock(form.quantity)}
							<Button
								size="sm"
								variant="ghost"
								class="reset"
								disabled={locked}
								onclick={() => (form.restock_threshold = 0)}>{text.resetThreshold}</Button
							>
						</div>
					</div>
				</Callout>
			{/if}
			{#if canBuy || paid}
				<div class="purchase">
					<Checkbox
						label="Учесть закупку в кассе"
						disabled={locked}
						bind:checked={() => paid, setPaid}
						hint={paid ? undefined : 'Без галочки изменится только остаток на складе.'}
					/>
					{#if paid}
						{#if !canBuy}
							<div class="problem" tabindex="-1">
								<Callout tone="warning"
									>Оплата недоступна. Проверьте права на кассу и версию сервера.</Callout
								>
							</div>
						{:else}
							<div class="grid">
								<MoneyInput
									label="Оплачено"
									placeholder="Сумма за партию"
									required
									disabled={locked}
									error={amountError}
									bind:invalid={amountInvalid}
									bind:value={() => amount, (v) => (enteredAmount = v)}
								/>
								<SegmentedControl
									label="Способ оплаты"
									options={paymentMethods}
									bind:value={paymentMethod}
									disabled={locked}
								/>
							</div>
							<TextInput
								label="Примечание к закупке"
								bind:value={purchaseNote}
								disabled={locked}
								maxlength={500}
								placeholder="Например, поставщик"
							/>
							{#if amount && !amountInvalid && !missingPoint}
								<p class="hint">
									Касса · {pointName(app.points, point || null)} ·
									<strong class="num">{formatMoney(-amount)}</strong>
								</p>
								{#if !priceInvalid && !quantityInvalid && form.quantity > 0 && amount !== cost}
									<p class="hint">
										Себестоимость в заказе берётся из поля «Цена» и составит {formatMoney(
											form.price
										)} за штуку.
									</p>
								{/if}
							{/if}
						{/if}
					{/if}
				</div>
			{/if}
			{#if racksFailed}
				<Callout tone="warning"
					>{t.places.racksFailed}
					{#snippet actions()}
						<Button size="sm" disabled={locked} onclick={loadRacks}>{ru.common.retry}</Button>
					{/snippet}
				</Callout>
			{/if}
			<div class="grid">
				{#if cells.length > 0}
					<div>
						<Combobox
							label={t.places.cell}
							placeholder={t.places.cellPlaceholder}
							items={cells}
							allowCustom={false}
							hint={!cellText
								? t.places.addHint
								: !quantityInvalid && form.quantity === 0
									? t.places.zeroHint
									: undefined}
							error={errors.place}
							disabled={locked}
							bind:value={cellText}
							onselect={(value) => (point = cells.find((c) => c.value === value)?.pointId ?? 0)}
						/>
						{#if cellText}
							<Button size="sm" variant="ghost" disabled={locked} onclick={() => (cellText = '')}>
								{t.map.unplaced}
							</Button>
						{/if}
					</div>
				{/if}
				<Textarea
					label={STOCK_FIELDS.note}
					error={errors.note}
					disabled={locked}
					bind:value={form.note}
				/>
			</div>
		{/key}
	</form>
	{#snippet footer()}
		<div class="actions" class:phone={display.phone}>
			{#if uncertain}
				<Button disabled={busy} onclick={close}>{text.close}</Button>
				<Button
					variant="primary"
					aria-label={ru.common.retry}
					{busy}
					disabled={busy}
					onclick={() => void submit('retry')}>{ru.common.retry}</Button
				>
			{:else}
				{#if catalog && display.phone}{@render againButton()}{/if}
				<Button
					variant={display.phone ? 'secondary' : 'ghost'}
					class="cancel"
					onclick={close}
					disabled={busy}>{ru.common.cancel}</Button
				>
				{#if catalog && !display.phone}{@render againButton()}{/if}
				<Button
					variant="primary"
					aria-label={t.addSubmit}
					busy={busy && !savingAgain}
					disabled={busy}
					onclick={() => void submit('finish')}>{t.addSubmit}</Button
				>
			{/if}
		</div>
	{/snippet}
</Dialog>

<ConfirmDialog
	bind:open={() => confirm !== null, (v) => !v && (confirm = null)}
	title={confirm === 'discard' ? text.discardTitle : text.sameTitle}
	description={confirm === 'discard' ? text.discardText : text.sameText(sampleId ?? 0)}
	tone={confirm === 'discard' ? 'danger' : 'primary'}
	confirmLabel={confirm === 'discard' ? text.discard : text.separate}
	onconfirm={decide}
/>

<style>
	:global(.mw-dialog):has(.form) :global(.mw-dialog-title) {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	:global(.mw-dialog.phone):has(.form) :global(.mw-dialog-title) {
		min-height: var(--control-md);
	}
	:global(.mw-dialog):has(.form) :global(.mw-dialog-title svg) {
		color: var(--accent);
		flex: none;
	}
	.form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.message {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
	}
	.message :global(svg) {
		flex: none;
		margin-top: var(--space-0-5);
	}
	.message :global(.btn.reset) {
		display: flex;
		color: inherit;
		font-weight: 600;
		padding-inline: 0;
	}
	.hint {
		margin: 0;
		font-size: var(--text-md);
		color: var(--text-2);
	}
	.consent {
		margin-top: var(--space-2);
	}
	.purchase {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3);
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}
	.purchase .grid {
		align-items: end;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 13rem), 1fr));
		gap: var(--space-3);
	}
	.grid.amounts {
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 11rem), 1fr));
	}
	.grid > div {
		min-width: 0;
	}
	.actions {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		width: 100%;
		gap: var(--space-2);
	}
	.actions :global(.cancel) {
		margin-right: auto;
	}
	.actions.phone {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.actions.phone :global(.btn) {
		height: auto;
		min-height: var(--touch-target);
		padding: var(--space-1) var(--space-1-5);
		margin: 0;
		white-space: normal;
		overflow-wrap: anywhere;
	}
	.actions.phone :global(.again) {
		grid-column: 1 / -1;
	}
	:global(.mw-dialog-foot):has(.actions.phone) {
		padding-bottom: max(var(--space-3), env(safe-area-inset-bottom, 0px));
	}
</style>
