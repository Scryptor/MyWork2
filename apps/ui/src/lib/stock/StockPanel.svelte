<!-- The panel of a stock position (decision 18): the fields saved by themselves, up to three photos, the
     history and «Удалить позицию». Without the right to edit it only reads. Which position is open lives
     in the address of «Склад». -->
<script lang="ts">
	import Tag from '@lucide/svelte/icons/tag';
	import { canUseThermal } from '#lib/labels/routing.svelte.js';
	import { openStockLabel } from '#lib/print/print.svelte.js';
	import Copy from '@lucide/svelte/icons/copy';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import { tick, untrack } from 'svelte';
	import type { StockSection } from '#lib/context-menu/stock.js';
	import type { StockCategory } from '$api/StockCategory';
	import type { StockItem } from '$api/StockItem';
	import type { StockRack } from '$api/StockRack';
	import { ApiError, errorMessage, errorReason } from '#lib/api/client.js';
	import { deleteStockItem, getStockItem, listStockRacks } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { sameValue } from '#lib/orders/merge.js';
	import OrderPhotos from '#lib/orders/OrderPhotos.svelte';
	import { createStockMedia, type Media } from '#lib/orders/photos.svelte.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import SlideOver from '#lib/ui/SlideOver.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import {
		closeStockEditor,
		createStockEditor,
		STOCK_EDIT_FIELDS,
		stockTitle,
		stockUnsavedText,
		type StockEditField,
		type StockEditor
	} from './editor.svelte.js';
	import {
		loadStockDictionaries,
		MAX_STOCK_PHOTOS,
		STOCK_FIELDS,
		stockFieldErrors
	} from './fields.js';
	import { categoryPath } from './categories.js';
	import { categoryText } from './category-text.js';
	import { deviceList } from './compatibility.js';
	import StockSuppliers from './catalog/StockSuppliers.svelte';
	import StockFields from './StockFields.svelte';
	import StockPlaces from './StockPlaces.svelte';
	import StockHistory from './StockHistory.svelte';
	import { stockCount } from './summary.svelte.js';
	import { openStockItemId } from './view.js';

	let {
		itemId,
		preferredPoint,
		categories = [],
		oncategorymap,
		oncopy,
		oncatalog,
		onclose,
		onchanged,
		ondeleted
	}: {
		/** The position open (from the address); null: the panel is closed. */
		itemId: number | null;
		preferredPoint?: number | null;
		categories?: StockCategory[];
		oncategorymap?: (categoryId: number | null) => void;
		oncopy?: (item: StockItem) => void;
		oncatalog?: () => void;
		/** The panel asks to be closed; its edits are saved by then. */
		onclose: () => void;
		/** Every answer of the server about the position: the list catches up. */
		onchanged?: (item: StockItem) => void;
		/** The position was deleted: the list asks again. */
		ondeleted?: () => void;
	} = $props();

	const t = ru.stock;

	/** The position shown, one editor per position; another position gets a new one. */
	let editor = $state.raw<StockEditor | null>(null);
	let media = $state.raw<Media | null>(null);
	let loadError = $state<string | null>(null);
	/** The position is not there: deleted. Asking again cannot help. */
	let gone = $state(false);
	let dictionaries = $state.raw({
		part_type: [] as string[],
		device_type: [] as string[],
		brand: [] as string[],
		color: [] as string[]
	});
	let deleting = $state.raw<StockItem | null>(null);
	let removing: StockEditor | null = null;
	let fields = $state<StockFields>();
	let previous = $state.raw<StockItem | null>(null);
	/** null — ожидаем ответ о шкафах. */
	let racks = $state.raw<StockRack[] | null>(null);
	let racksFailed = $state(false);
	let racksRevision = $state(0);

	const item = $derived(editor?.item ?? null);
	const canEdit = $derived(app.can('stock_edit'));
	const canDelete = $derived(app.can('stock_delete'));
	const canCopy = $derived(
		oncopy && app.stockCatalogSupported && app.can('stock_view') && app.can('stock_create')
	);
	const errors = $derived(stockFieldErrors(editor?.autosave.error ?? null));
	const title = $derived(item ? item.display_name : t.number(itemId ?? 0));

	// The choices come from the dictionaries, asked again at every opening: settings may have changed.
	const isOpen = $derived(itemId !== null);
	$effect(() => {
		if (!isOpen) return;
		let current = true;
		void loadStockDictionaries().then((lists) => {
			if (current) dictionaries = lists;
		});
		return () => {
			current = false;
		};
	});

	// The racks are asked again at every opening: they may have been changed on the map.
	$effect(() => {
		if (!isOpen) return;
		void racksRevision;
		racksFailed = false;
		racks = null;
		let current = true;
		void listStockRacks({})
			.then((list) => {
				if (current) racks = list;
			})
			.catch(() => {
				if (!current) return;
				racks = [];
				racksFailed = true;
			});
		return () => {
			current = false;
		};
	});

	let token = 0;
	let historyRevision = $state(0);
	let suppliersBlock = $state<StockSuppliers>();
	let historyBlock = $state<StockHistory>();
	let placesBlock = $state<StockPlaces>();
	let content = $state<HTMLElement>();
	type PanelAction = StockSection | 'duplicate' | 'label';
	let requested = $state.raw<{ id: number; section: PanelAction; sourcePoint?: number } | null>(
		null
	);

	export function runAction(id: number, section: PanelAction, sourcePoint?: number) {
		if (id === itemId) requested = { id, section, sourcePoint };
	}

	// Дожидаемся загрузки именно запрошенной позиции и забираем команду один раз.
	$effect(() => {
		const request = requested;
		if (!request) return;
		if (request.id !== itemId || gone || loadError) {
			requested = null;
			return;
		}
		const ed = editor;
		if (!ed || ed.item.id !== request.id || !placesBlock) return;
		requested = null;
		const { section } = request;
		if (section === 'offers') suppliersBlock?.expand();
		if (section === 'history') historyBlock?.expand();
		void tick().then(() => {
			if (ed !== editor || itemId !== request.id || requested) return;
			if (section === 'duplicate') return void copy();
			if (section === 'label') return void label();
			if (section === 'balance' || section === 'transfer') {
				void placesBlock?.editBalance(section === 'transfer', request.sourcePoint);
				return;
			}
			const target = content?.querySelector<HTMLElement>('[data-stock-section="' + section + '"]');
			target?.focus({ preventScroll: true });
			target?.scrollIntoView({ block: 'start' });
		});
	});

	export function refreshOffers() {
		if (!suppliersBlock) return;
		suppliersBlock.refresh();
		historyRevision++;
	}

	$effect(() => {
		const id = itemId;
		untrack(() => void load(id));
	});

	async function load(id: number | null) {
		const mine = ++token;
		if (id === null) {
			swap(null);
			loadError = null;
			gone = false;
			return;
		}
		if (editor?.item.id === id) return;
		loadError = null;
		gone = false;
		// The position before is not shown while the next one loads.
		swap(null);
		try {
			const loaded = await getStockItem(id);
			if (mine !== token) return;
			swap(
				createStockEditor(loaded, {
					emit: (saved) => {
						onchanged?.(saved);
						// A quantity or a threshold may have moved the position in or out of «Докупить».
						stockCount.refresh();
					}
				})
			);
		} catch (e) {
			if (mine !== token) return;
			swap(null);
			gone = e instanceof ApiError && e.code === 'not_found';
			loadError = errorMessage(e);
		}
	}

	function swap(next: StockEditor | null) {
		deleting = null;
		const old = editor;
		editor = next;
		// What was typed is still saved; a failure is told.
		if (old) closeStockEditor(old);
		media?.detach();
		media?.retire();
		media = next ? createStockMedia(next.item.id) : null;
	}

	/** Own edits saved; a failure is told and the panel stays (its indicator offers «Повторить»). */
	async function saved(ed: StockEditor): Promise<boolean> {
		if (editor === ed && fields?.commitPending() === false) return false;
		if (!ed.unsaved) return true;
		const ok = await ed.flush();
		if (!ok && editor === ed) toast.show({ message: stockUnsavedText(ed), tone: 'danger' });
		return ok;
	}

	/** Before another position is shown or the panel closes: own edits are saved; false keeps the panel. */
	export function leave(): Promise<boolean> {
		return editor ? saved(editor) : Promise.resolve(true);
	}

	async function close() {
		if (await leave()) onclose();
	}

	async function showCategoryMap(ed: StockEditor) {
		if ((await saved(ed)) && ed === editor) oncategorymap?.(ed.item.category_id);
	}

	// Any way out of this position waits for the save too and then goes on, as the client panel does. The
	// list's own changes (filter, sort) keep this position open: nothing to wait.
	leaveGuard<StockEditor>({
		editor: () => editor,
		unsaved: (ed) => ed.unsaved || !!fields?.hasPending(),
		saved,
		skip: (nav, ed) => {
			const to = nav.to?.url;
			return (
				!!to &&
				!nav.willUnload &&
				to.pathname === nav.from?.url.pathname &&
				openStockItemId(to.searchParams) === ed.item.id
			);
		}
	});
	// The screen goes: what is typed is still sent, a failure is told.
	$effect(
		() => () =>
			untrack(() => {
				if (editor) closeStockEditor(editor);
				media?.detach();
				media?.retire();
			})
	);

	async function showCatalog(ed: StockEditor) {
		if ((await saved(ed)) && ed === editor) oncatalog?.();
	}

	async function copy() {
		const ed = editor;
		if (ed && (await saved(ed)) && ed === editor && canCopy) oncopy?.(ed.item);
	}

	async function askDelete() {
		const ed = editor;
		if (!ed || !(await saved(ed)) || ed !== editor) return;
		previous = null;
		deleting = ed.item;
	}

	function fieldText(row: StockItem, field: StockEditField) {
		if (field === 'category_id') return categoryPath(categories, row.category_id);
		if (field === 'compatibility') return deviceList(row.compatibility) || '—';
		if (field === 'price') return formatMoney(row.price);
		if (field === 'quantity') return t.pieces(row.quantity);
		return String(row[field]) || '—';
	}

	const placement = (row: StockItem) =>
		row.places.map((p) => t.places.line(p.code, p.quantity)).join(', ') || '—';

	function deletedElsewhere(ed: StockEditor) {
		if (ed !== editor || removing === ed) return;
		if (ed.unsaved || fields?.hasPending()) {
			toast.show({ message: t.unsaved(stockTitle(ed.item), t.lostDeleted), tone: 'danger' });
			ed.drop();
		}
		swap(null);
		gone = true;
	}

	/** Разрешение на удаление относится только к той версии, которую видел сотрудник. */
	async function remove() {
		const ed = editor;
		const seen = deleting;
		if (!ed || !seen || ed.item.id !== seen.id) return;
		removing = ed;
		try {
			await ed.run(
				async (version) => {
					await deleteStockItem(seen.id, version);
					return ed.item;
				},
				{ expectedVersion: seen.version }
			);
		} catch (e) {
			if (editor !== ed) return;
			if (e instanceof ApiError && e.code === 'not_found') {
				removing = null;
				deletedElsewhere(ed);
				return;
			}
			if (isConflict(e) && ed.item.version > seen.version) {
				previous = seen;
				deleting = ed.item;
			} else {
				toast.show({ message: t.deleteFailed(errorReason(e)), tone: 'danger' });
			}
			return false;
		} finally {
			if (removing === ed) removing = null;
		}
		stockCount.refresh();
		toast.show({ message: t.deleted });
		if (editor !== ed) return;
		// Nothing of it is left to save.
		ed.drop();
		ondeleted?.();
		onclose();
	}

	async function label() {
		const ed = editor;
		if (ed && (await saved(ed)) && ed === editor) openStockLabel(ed.item.id);
	}
	const menu = $derived.by(() => {
		const actions: MenuItem[] = [];
		if (canCopy) actions.push({ label: t.entry.copy, icon: Copy, onselect: () => void copy() });
		if (canDelete)
			actions.push({
				label: t.deleteItem,
				icon: Trash2,
				danger: true,
				onselect: () => void askDelete()
			});
		return actions;
	});
</script>

<SlideOver grouped bind:open={() => itemId !== null, (v) => !v && void close()} {title}>
	{#snippet actions()}
		{#if item && editor && canUseThermal() && app.can('stock_view')}<IconButton
				label="Этикетка"
				icon={Tag}
				variant="ghost"
				onclick={() => void label()}
			/>{/if}
		{#if item && menu.length}
			<DropdownMenu items={menu} label={ru.order.moreActions}>
				{#snippet trigger(props)}
					<IconButton {...props} label={ru.order.moreActions} icon={Ellipsis} variant="ghost" />
				{/snippet}
			</DropdownMenu>
		{/if}
	{/snippet}
	{#snippet header()}
		{#if item && editor}
			<p class="meta num">
				<span>{t.article(item.id)}</span>
				<SaveIndicator {editor} />
			</p>
		{/if}
	{/snippet}

	<div class="content" bind:this={content}>
		{#if editor && item}
			{@const ed = editor}
			{#key ed}
				<Card padding="sm">
					<StockPlaces
						bind:this={placesBlock}
						editor={ed}
						{racks}
						{canEdit}
						{preferredPoint}
						ongone={deletedElsewhere}
						onretryracks={racksFailed ? () => racksRevision++ : undefined}
					/>
				</Card>
				<StockFields
					bind:this={fields}
					{item}
					{categories}
					autosave={ed.autosave}
					{dictionaries}
					readonly={!canEdit}
					{errors}
					conflicts={ed.conflicts}
					flashed={ed.flashed}
					onkeep={(f) => ed.keep(f)}
					ontake={(f) => ed.take(f)}
					onflashend={(f) => ed.endFlash(f)}
				>
					{#snippet suppliers()}
						{#if app.stockCatalogSupported && app.can('stock_view')}
							<div data-stock-section="offers" tabindex="-1">
								<StockSuppliers
									bind:this={suppliersBlock}
									editor={ed}
									{saved}
									oncatalog={oncatalog ? () => showCatalog(ed) : undefined}
									onchanged={() => historyRevision++}
								/>
							</div>
						{/if}
					{/snippet}
					{#snippet categoryMap()}
						{#if oncategorymap && (categories.length > 0 || item.category_id !== null)}
							<div class="category-map">
								<Button
									variant="ghost"
									size="sm"
									icon={MapPin}
									onclick={() => void showCategoryMap(ed)}
								>
									{categoryText.showOnMap}
								</Button>
							</div>
						{/if}
					{/snippet}
				</StockFields>
				<Card padding="none">
					{#if media}
						<div class="photos">
							<OrderPhotos panel {media} max={MAX_STOCK_PHOTOS} readonly={!canEdit} />
						</div>
					{/if}
					<div data-stock-section="history" tabindex="-1">
						<StockHistory
							bind:this={historyBlock}
							itemId={item.id}
							version={item.version}
							revision={historyRevision}
						/>
					</div>
				</Card>
			{/key}
		{:else if gone}
			<Callout tone="info" title={t.gone}>{t.goneHint}</Callout>
		{:else if loadError}
			<Callout tone="danger" title={t.loadItemFailed}>
				{loadError}
				{#snippet actions()}
					<Button size="sm" onclick={() => void load(itemId)}>{ru.common.retry}</Button>
				{/snippet}
			</Callout>
		{:else}
			<div class="loading" aria-busy="true">
				<Skeleton height="2.5rem" />
				<Skeleton height="4rem" />
				<Skeleton height="2.5rem" width="80%" />
			</div>
		{/if}
	</div>
</SlideOver>

<ConfirmDialog
	bind:open={() => deleting !== null, (v) => !v && (deleting = null)}
	title={previous ? t.deleteConflict : t.deleteTitle}
	description={previous ? t.deleteReview : t.deleteText}
	confirmLabel={t.deleteItem}
	onconfirm={remove}
>
	{#snippet details()}
		{#if deleting}
			<div class="review">
				<strong>{deleting.display_name} · {t.article(deleting.id)}</strong>
				{#if previous}
					{#each STOCK_EDIT_FIELDS as field (field)}
						{#if !sameValue(previous[field], deleting[field])}
							<div>
								{STOCK_FIELDS[field]} · {fieldText(previous, field)} →
								<strong>{fieldText(deleting, field)}</strong>
							</div>
						{/if}
					{/each}
					{#if placement(previous) !== placement(deleting)}
						<div>
							{t.places.title} · {placement(previous)} → <strong>{placement(deleting)}</strong>
						</div>
					{/if}
					<div>{t.deleteText}</div>
				{:else}
					<div>{t.pieces(deleting.quantity)} · {formatMoney(deleting.price)}</div>
				{/if}
			</div>
		{/if}
	{/snippet}
</ConfirmDialog>

<style>
	.category-map :global(.btn) {
		height: auto;
		min-height: var(--control-sm);
		max-width: 100%;
		white-space: normal;
		overflow-wrap: anywhere;
		padding-block: var(--space-1);
	}
	.review {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-3);
		overflow-wrap: anywhere;
	}
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1-5);
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.content {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.photos {
		border-bottom: 1px solid var(--border);
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
</style>
