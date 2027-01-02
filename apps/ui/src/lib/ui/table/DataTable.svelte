<script lang="ts" generics="Row">
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import { createVirtualizer } from '@tanstack/svelte-virtual';
	import { tick, untrack, type Snippet } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import type { RowContext } from '#lib/context-menu/types.js';
	import { sameValue } from '#lib/orders/merge.js';
	import { display, prefs } from '#lib/design/prefs.svelte.js';
	import { ROW_REM } from './sizes.js';
	import { ru } from '#lib/i18n/ru.js';
	import EmptyState from '../EmptyState.svelte';
	import Button from '../Button.svelte';
	import Callout from '../Callout.svelte';
	import Skeleton from '../Skeleton.svelte';
	import ColumnsMenu from './ColumnsMenu.svelte';
	import RowCheck from './RowCheck.svelte';
	import {
		clampColumnWidth,
		COLUMN_MIN_WIDTH,
		loadColumnPrefs,
		saveColumnPrefs
	} from './column-prefs.js';
	import { rangeSelect } from './selection.js';
	import type { Column, ColumnPrefs, RowId, SortState } from './types.js';

	let {
		rows,
		viewKey,
		columns,
		rowId,
		storageKey,
		fallbackStorageKey,
		visibleColumns,
		oncolumnschange,
		ariaLabel,
		sort = null,
		onsortchange,
		selectable = false,
		selectionLocked = false,
		selected = $bindable(new Set<RowId>()),
		activeId = $bindable(null),
		onopen,
		contextMenu,
		loading = false,
		loadError,
		onretry,
		empty,
		rowClass,
		onendreached,
		flashIds
	}: {
		rows: Row[];
		/** Смена фильтра или сортировки возвращает к началу после получения новых строк. */
		viewKey?: string;
		columns: Column<Row>[];
		rowId: (r: Row) => RowId;
		/** Column widths, order and visibility are kept on this device under this key. */
		storageKey: string;
		/** Прежние настройки устройства до первой персональной правки. */
		fallbackStorageKey?: string;
		visibleColumns?: string[];
		oncolumnschange?: (ids: string[]) => void;
		ariaLabel: string;
		/** The table only reports a header click (`onsortchange`): the rows come sorted from outside. */
		sort?: SortState | null;
		onsortchange?: (s: SortState) => void;
		selectable?: boolean;
		/**
		 * A bulk action runs on the selected rows: the selection stays as it is until it ends (the
		 * checkboxes are off), so nothing picked meanwhile is lost when the action clears it.
		 */
		selectionLocked?: boolean;
		selected?: Set<RowId>;
		/** The row under the keyboard cursor, the one open in a panel (`aria-current`, not a selection). */
		activeId?: RowId | null;
		onopen?: (r: Row) => void;
		contextMenu?: (row: Row, column?: string) => RowContext | null;
		loading?: boolean;
		loadError?: string;
		onretry?: () => void;
		empty?: Snippet;
		rowClass?: (r: Row) => string | undefined;
		/** Asked when the last visible row is within 20 of the end of `rows`, once per `rows` array. */
		onendreached?: () => void;
		/** A new array briefly highlights these rows (changed on another computer). */
		flashIds?: RowId[];
	} = $props();

	const uid = $props.id();

	// Sizes follow the UI scale: whole-pixel row height by density (for the virtualizer and the DOM
	// alike), column widths (stored for the normal size) scaled like the text.
	const scale = $derived(display.value.scale);
	const rowPx = $derived(Math.round(ROW_REM[prefs.value.density] * 16 * scale));

	// Columns: what this device changed, saved at once.
	let colPrefs = $derived.by(() => {
		const saved = loadColumnPrefs(storageKey, columns, fallbackStorageKey);
		if (!visibleColumns) return saved;
		const hidden = columns.filter((c) => !visibleColumns.includes(c.id)).map((c) => c.id);
		return { ...saved, hidden };
	});
	function commit(next: ColumnPrefs) {
		const visibilityChanged = next.hidden !== colPrefs.hidden;
		if (visibilityChanged) {
			oncolumnschange?.(columns.filter((c) => !next.hidden.includes(c.id)).map((c) => c.id));
		}
		colPrefs = next;
		// Временный набор колонок из адреса не должен стать настройкой устройства.
		const hidden =
			visibleColumns && !visibilityChanged
				? loadColumnPrefs(storageKey, columns, fallbackStorageKey).hidden
				: next.hidden;
		saveColumnPrefs(storageKey, { ...next, hidden });
	}
	const byId = $derived(new Map(columns.map((c) => [c.id, c])));
	const visible = $derived(
		colPrefs.order.flatMap((id) => {
			const c = byId.get(id);
			return c && !colPrefs.hidden.includes(id) ? [c] : [];
		})
	);
	// The table fills its width: text columns (`flex`) share what is left, down to their minimum; the
	// others, and every column the user resized, keep their width. Below the sum of those the table
	// scrolls sideways.
	let resizing = $state<{ id: string; width: number } | null>(null);
	interface Track {
		css: string;
		/** px at this scale. */
		min: number;
		flexible: boolean;
	}
	function trackOf(c: Column<Row>): Track {
		const set = resizing?.id === c.id ? resizing.width : colPrefs.widths[c.id];
		if (set !== undefined) {
			const px = Math.round(set * scale);
			return { css: `${px}px`, min: px, flexible: false };
		}
		if (c.flex) {
			const min = Math.round((c.minWidth ?? COLUMN_MIN_WIDTH) * scale);
			return { css: `minmax(${min}px, ${c.width}fr)`, min, flexible: true };
		}
		const px = Math.round(c.width * scale);
		return { css: `${px}px`, min: px, flexible: false };
	}
	const tracks = $derived(visible.map(trackOf));
	const template = $derived(
		[
			...(selectable ? ['var(--control-lg)'] : []),
			...tracks.map((t) => t.css),
			// The last cell («Колонки») takes the rest only when no column does.
			tracks.some((t) => t.flexible) ? 'var(--control-lg)' : 'minmax(var(--control-lg), 1fr)'
		].join(' ')
	);
	const minWidth = $derived(
		`calc(${tracks.reduce((sum, t) => sum + t.min, 0)}px + ${selectable ? 2 : 1} * var(--control-lg))`
	);

	// Virtual rows. The sticky header is inside the scroller, one row high: rows start below it.
	let scroller = $state<HTMLDivElement | null>(null);
	/** The visible width of the table: the empty state is centred in it, not in the whole width. */
	let viewWidth = $state(0);
	$effect(() => {
		const el = scroller;
		// No ResizeObserver (jsdom): the empty state takes the whole width, as before.
		if (!el || typeof ResizeObserver === 'undefined') return;
		const observer = new ResizeObserver(() => (viewWidth = el.clientWidth));
		observer.observe(el);
		return () => observer.disconnect();
	});
	const skeletons = $derived(loading ? (rows.length === 0 ? 8 : 3) : 0);
	const virtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
		count: 0,
		getScrollElement: () => null,
		estimateSize: () => 40,
		overscan: 10
	});
	let measuredPx = 0;
	$effect(() => {
		const size = rowPx;
		const el = scroller;
		const list = rows;
		const count = list.length + skeletons;
		untrack(() => {
			$virtualizer.setOptions({
				count,
				getScrollElement: () => el,
				estimateSize: () => size,
				scrollMargin: size,
				scrollPaddingStart: size,
				getItemKey: (i) => {
					const row = list[i];
					return row === undefined ? `skeleton-${i}` : rowId(row);
				}
			});
			if (size !== measuredPx) {
				// The first visible row stays first: the offset in rows is kept, not the one in pixels.
				const was = measuredPx;
				const rowsAbove = el && was > 0 ? el.scrollTop / was : 0;
				measuredPx = size;
				$virtualizer.measure();
				if (el && was > 0 && el.scrollTop > 0) {
					// After the new total height is in the DOM: taller rows would otherwise clamp it.
					const top = Math.round(rowsAbove * size);
					void tick().then(() => {
						if (scroller === el) el.scrollTop = top;
					});
				}
			}
		});
	});
	const items = $derived($virtualizer.getVirtualItems());
	const totalSize = $derived($virtualizer.getTotalSize());

	const indexById = $derived(new Map(rows.map((r, i) => [rowId(r), i])));
	const activeIndex = $derived(activeId === null ? -1 : (indexById.get(activeId) ?? -1));
	const activeRendered = $derived(activeIndex >= 0 && items.some((it) => it.index === activeIndex));
	const rowDomId = (index: number) => `${uid}-row-${index}`;

	let previousView: string | undefined;
	let previousRows: Row[] | undefined;
	let resetPending = false;
	let lastActive: { id: RowId; index: number } | null = null;
	$effect(() => {
		if (previousRows && previousView !== viewKey) resetPending = true;
		previousView = viewKey;
		// Ответ на новый запрос может прийти позже правки одной из старых строк.
		if (resetPending && !loading && previousRows !== rows) {
			resetPending = false;
			lastActive = null;
			if (scroller) scroller.scrollTop = 0;
		}
		previousRows = rows;
		if (activeId === null) lastActive = null;
		else if (activeIndex >= 0) lastActive = { id: activeId, index: activeIndex };
	});

	// The active row stays in view, whoever moved it.
	$effect(() => {
		const id = activeId;
		if (id === null) return;
		untrack(() => {
			const index = indexById.get(id);
			if (index !== undefined) $virtualizer.scrollToIndex(index, { align: 'auto' });
		});
	});

	// Once per `rows` array: a page more or a list sorted anew may ask again, scrolling may not.
	let requestedFor: Row[] | null = null;
	const failed = $derived(rows.length > 0 && !loading && !!loadError);
	$effect(() => {
		const v = $virtualizer;
		const list = rows;
		if (loading || loadError || list.length === 0 || !onendreached || requestedFor === list) return;
		v.getVirtualItems();
		const last = v.range?.endIndex ?? -1;
		if (last >= 0 && last >= list.length - 20) {
			requestedFor = list;
			untrack(() => onendreached?.());
		}
	});

	// Flash: an alternating tag restarts the animation when the same row flashes again.
	const FLASH_MS = 1200; // --duration-flash
	const flashing = new SvelteMap<RowId, number>();
	let flashGen = 0;
	const flashTimers: ReturnType<typeof setTimeout>[] = [];
	$effect(() => {
		const ids = flashIds ?? [];
		if (ids.length === 0) return;
		untrack(() => {
			const gen = ++flashGen;
			for (const id of ids) flashing.set(id, gen);
			const timer = setTimeout(() => {
				flashTimers.splice(flashTimers.indexOf(timer), 1);
				for (const id of ids) if (flashing.get(id) === gen) flashing.delete(id);
			}, FLASH_MS);
			flashTimers.push(timer);
		});
	});
	$effect(() => () => flashTimers.forEach((t) => clearTimeout(t)));

	function sortOf(c: Column<Row>): 'ascending' | 'descending' | undefined {
		if (sort?.columnId !== c.id) return undefined;
		return sort.descending ? 'descending' : 'ascending';
	}
	function toggleSort(c: Column<Row>) {
		onsortchange?.({
			columnId: c.id,
			descending: sort?.columnId === c.id ? !sort.descending : true
		});
	}

	// Selection: checkboxes, Shift+click ranges from the anchor (the row clicked or toggled last).
	let anchor: RowId | null = null;
	// A new data set (another filter) must not leave rows selected that are not on the screen: bulk actions
	// would reach them. The next page of the same list keeps what is selected.
	$effect(() => {
		const known = indexById;
		untrack(() => {
			if (selected.size === 0) return;
			const kept = [...selected].filter((id) => known.has(id));
			if (kept.length !== selected.size) selected = new Set(kept);
			if (anchor !== null && !known.has(anchor)) anchor = null;
		});
	});
	const selectedHere = $derived(rows.reduce((n, r) => (selected.has(rowId(r)) ? n + 1 : n), 0));
	const allSelected = $derived(rows.length > 0 && selectedHere === rows.length);

	function toggle(id: RowId) {
		if (selectionLocked) return;
		selected = selected.has(id)
			? new Set([...selected].filter((x) => x !== id))
			: new Set([...selected, id]);
		anchor = id;
	}
	function extendTo(id: RowId) {
		if (selectionLocked) return;
		selected = new Set([...selected, ...rangeSelect(rows.map(rowId), anchor ?? id, id)]);
	}
	function onSelectAll() {
		if (selectionLocked) return;
		const here = new Set(rows.map(rowId));
		selected = allSelected
			? new Set([...selected].filter((id) => !here.has(id)))
			: new Set([...selected, ...here]);
	}
	function onRowCheck(e: MouseEvent, index: number) {
		e.stopPropagation();
		const row = rows[index];
		if (row === undefined) return;
		const id = rowId(row);
		if (e.shiftKey) extendTo(id);
		else toggle(id);
		scroller?.focus({ preventScroll: true });
	}

	function rowIndexOf(target: EventTarget | null): number {
		if (!(target instanceof Element)) return -1;
		const el = target.closest<HTMLElement>('[data-index]');
		return el && scroller?.contains(el) ? Number(el.dataset.index) : -1;
	}
	function onGridMouseDown(e: MouseEvent) {
		// Shift+click on a row selects rows, not text.
		if (e.shiftKey && rowIndexOf(e.target) >= 0) {
			e.preventDefault();
			scroller?.focus({ preventScroll: true });
		}
	}
	function onGridClick(e: MouseEvent) {
		const index = rowIndexOf(e.target);
		const row = index >= 0 ? rows[index] : undefined;
		if (row === undefined) return;
		if (
			e.target instanceof Element &&
			e.target.closest('a, button, input, select, textarea, label')
		) {
			return;
		}
		scroller?.focus({ preventScroll: true });
		const id = rowId(row);
		if (e.shiftKey && selectable) {
			extendTo(id);
			return;
		}
		activeId = id;
		anchor = id;
		onopen?.(row);
	}

	function pageSize(): number {
		return Math.max(1, Math.floor((scroller?.clientHeight ?? 0) / rowPx) - 2);
	}
	function moveTo(index: number) {
		const row = rows[index];
		if (row === undefined) return;
		activeId = rowId(row);
		$virtualizer.scrollToIndex(index, { align: 'auto' });
	}
	function onKeydown(e: KeyboardEvent) {
		if (e.target !== scroller || e.altKey || e.ctrlKey || e.metaKey) return;
		const n = rows.length;
		if (n === 0) return;
		const at = activeIndex;
		const removedAt = at < 0 && lastActive?.id === activeId ? lastActive.index : -1;
		const origin = Math.max(at, removedAt);
		const current = at >= 0 ? rows[at] : undefined;
		let next: number;
		switch (e.key) {
			case 'ArrowDown':
				next = removedAt >= 0 ? removedAt : at + 1;
				break;
			case 'ArrowUp':
				next = Math.max(0, origin - 1);
				break;
			case 'PageDown':
				next = origin < 0 ? 0 : origin + pageSize();
				break;
			case 'PageUp':
				next = Math.max(0, origin - pageSize());
				break;
			case 'Home':
				next = 0;
				break;
			case 'End':
				next = n - 1;
				break;
			case 'Enter':
				if (current === undefined) return;
				e.preventDefault();
				anchor = rowId(current);
				onopen?.(current);
				return;
			case ' ':
				if (!selectable || current === undefined) return;
				e.preventDefault();
				toggle(rowId(current));
				return;
			default:
				return;
		}
		e.preventDefault();
		moveTo(Math.min(n - 1, next));
	}

	// Width: drag the header edge, double click returns the default.
	const RESIZE_SLOP = 4; // px
	function startResize(e: PointerEvent, c: Column<Row>) {
		if (e.button !== 0) return;
		e.preventDefault();
		const handle = e.currentTarget;
		if (handle instanceof HTMLElement) {
			try {
				handle.setPointerCapture(e.pointerId);
			} catch {
				// capture is a nicety: the window listeners below do the work
			}
		}
		const startX = e.clientX;
		const k = scale;
		// From the width it has on screen: a flexible column becomes fixed at it.
		const cell = e.currentTarget instanceof HTMLElement ? e.currentTarget.parentElement : null;
		const startWidth =
			colPrefs.widths[c.id] ?? (cell ? cell.getBoundingClientRect().width / k : c.width);
		resizing = { id: c.id, width: startWidth };
		// A click with a shaking hand is not a drag: a flexible column would become fixed at its width.
		let dragged = false;
		const move = (ev: PointerEvent) => {
			if (Math.abs(ev.clientX - startX) >= RESIZE_SLOP) dragged = true;
			resizing = {
				id: c.id,
				width: clampColumnWidth(startWidth + (ev.clientX - startX) / k, c.minWidth)
			};
		};
		const end = () => {
			window.removeEventListener('pointermove', move);
			window.removeEventListener('pointerup', end);
			window.removeEventListener('pointercancel', end);
			const done = resizing;
			resizing = null;
			if (dragged && done && done.width !== startWidth) {
				commit({ ...colPrefs, widths: { ...colPrefs.widths, [c.id]: done.width } });
			}
		};
		window.addEventListener('pointermove', move);
		window.addEventListener('pointerup', end);
		window.addEventListener('pointercancel', end);
	}
	/** Back to the default: a flexible column shares the spare width again. */
	function resetWidth(c: Column<Row>) {
		const widths = { ...colPrefs.widths };
		delete widths[c.id];
		commit({ ...colPrefs, widths });
	}

	let columnMenu: ReturnType<typeof ColumnsMenu>;
	function tableMenu(target: Element, keyboard: boolean): RowContext | null {
		const cell = target.closest<HTMLElement>('[data-menu-column]');
		const column = cell?.dataset.menuColumn;
		if (cell?.getAttribute('role') === 'columnheader' && column) {
			const c = byId.get(column);
			if (!c) return null;
			const sortable = c.sortable && !!onsortchange;
			return {
				section: 'headers',
				anchor: cell,
				fields: { 'колонка.название': c.header },
				commands: {
					ascending: sortable && {
						checked: sortOf(c) === 'ascending',
						run: () => onsortchange?.({ columnId: c.id, descending: false })
					},
					descending: sortable && {
						checked: sortOf(c) === 'descending',
						run: () => onsortchange?.({ columnId: c.id, descending: true })
					},
					hide: visible.length > 1 && {
						run: () => commit({ ...colPrefs, hidden: [...colPrefs.hidden, c.id] })
					},
					resetWidth: colPrefs.widths[c.id] !== undefined && { run: () => resetWidth(c) },
					columns: { run: () => columnMenu.show() }
				}
			};
		}
		if (!contextMenu) return null;
		const cursor = keyboard && target === scroller;
		const index = cursor ? activeIndex : rowIndexOf(target);
		const row = rows[index];
		if (row === undefined) return null;
		const anchor = cursor
			? scroller?.querySelector<HTMLElement>('[aria-current=true]')
			: target.closest<HTMLElement>('[data-index]');
		if (!anchor) return null;
		const context = contextMenu(row, column);
		if (!context) return null;
		const key = rowId(row);
		return {
			...context,
			anchor,
			valid() {
				// После обновления списка объект новый даже у неизменившейся строки.
				// Одной версии мало, например оплата меняет остаток без смены версии.
				const current = rows[index];
				return (
					current !== undefined &&
					rowId(current) === key &&
					sameValue(current, row) &&
					context.valid?.() !== false
				);
			}
		};
	}
</script>

<!-- max-height: a parent without a height of its own would let the table grow with all its rows; then the
     window is its limit and it scrolls inside. A parent with a height shorter than that still wins. -->
<div class="mw-table" style:--cols={template} style:--table-min={minWidth} style:max-height="100vh">
	<div
		bind:this={scroller}
		use:rowMenu={tableMenu}
		class="scroller"
		role="grid"
		tabindex="0"
		aria-label={ariaLabel}
		aria-multiselectable={selectable ? 'true' : undefined}
		aria-rowcount={rows.length + 1 + Number(failed)}
		aria-busy={loading ? 'true' : undefined}
		aria-activedescendant={activeRendered ? rowDomId(activeIndex) : undefined}
		onkeydown={onKeydown}
		onmousedown={onGridMouseDown}
		onclick={onGridClick}
	>
		<div class="head" role="rowgroup" style:height="{rowPx}px">
			<div class="hrow" role="row" aria-rowindex={1}>
				{#if selectable}
					<div class="cell check" role="columnheader">
						<RowCheck
							checked={allSelected}
							indeterminate={!allSelected && selectedHere > 0}
							label={ru.table.selectAll}
							disabled={selectionLocked}
							onclick={onSelectAll}
						/>
					</div>
				{/if}
				{#each visible as c (c.id)}
					{@const order = sortOf(c)}
					<div
						class="cell hcell {c.align ?? 'start'}"
						role="columnheader"
						aria-sort={order}
						data-menu-column={c.id}
					>
						{#if c.sortable}
							<button type="button" class="sort" onclick={() => toggleSort(c)}>
								<span class="text" title={c.header}>{c.header}</span>
								{#if order === 'descending'}
									<ArrowDown size={14} aria-hidden="true" />
								{:else if order === 'ascending'}
									<ArrowUp size={14} aria-hidden="true" />
								{/if}
							</button>
						{:else}
							<span class="text" title={c.header}>{c.header}</span>
						{/if}
						<!-- Mouse and touch only: widths also reset by double click; the keyboard reorders and
						     hides columns in «Колонки». -->
						<span
							class="resize"
							class:dragging={resizing?.id === c.id}
							aria-hidden="true"
							onpointerdown={(e) => startResize(e, c)}
							ondblclick={() => resetWidth(c)}
						></span>
					</div>
				{/each}
				<div class="cell tail" role="columnheader">
					<ColumnsMenu bind:this={columnMenu} {columns} bind:prefs={() => colPrefs, commit} />
				</div>
			</div>
		</div>
		<div
			class="body"
			role="rowgroup"
			style:height={rows.length > 0 || loading ? `${totalSize}px` : undefined}
		>
			{#if rows.length === 0 && !loading}
				<div class="empty" role="row" aria-rowindex={2}>
					<div
						class="empty-cell"
						role="gridcell"
						style:width={viewWidth ? `${viewWidth}px` : undefined}
					>
						{#if empty}{@render empty()}{:else}<EmptyState title={ru.table.empty} />{/if}
					</div>
				</div>
			{:else}
				{#each items as item (item.key)}
					{@const row = rows[item.index]}
					{#if row !== undefined}
						{@const id = rowId(row)}
						{@const active = id === activeId}
						{@const flash = flashing.get(id)}
						<!-- aria-current: the cursor row; aria-selected: the checked rows (selectable tables only). -->
						<div
							id={rowDomId(item.index)}
							class={['row', rowClass?.(row), { active, checked: selected.has(id) }]}
							role="row"
							aria-rowindex={item.index + 2}
							aria-current={active ? 'true' : undefined}
							aria-selected={selectable ? selected.has(id) : undefined}
							data-index={item.index}
							data-flash={flash === undefined ? undefined : flash % 2 ? 'a' : 'b'}
							style:height="{item.size}px"
							style:transform="translateY({item.start - rowPx}px)"
						>
							{#if selectable}
								<div class="cell check" role="gridcell">
									<RowCheck
										checked={selected.has(id)}
										label={ru.table.selectRow}
										tabindex={-1}
										disabled={selectionLocked}
										onclick={(e) => onRowCheck(e, item.index)}
									/>
								</div>
							{/if}
							{#each visible as c (c.id)}
								<div class="cell {c.align ?? 'start'}" role="gridcell" data-menu-column={c.id}>
									<span class="text">{@render c.cell(row, c.id)}</span>
								</div>
							{/each}
							<div class="cell tail" aria-hidden="true"></div>
						</div>
					{:else}
						<div
							class="row skeleton"
							aria-hidden="true"
							style:height="{item.size}px"
							style:transform="translateY({item.start - rowPx}px)"
						>
							{#if selectable}<div class="cell check"></div>{/if}
							{#each visible as c (c.id)}
								<div class="cell"><Skeleton width="70%" height="0.75rem" /></div>
							{/each}
							<div class="cell tail"></div>
						</div>
					{/if}
				{/each}
			{/if}
		</div>
		{#if failed}
			<div class="empty" role="row" aria-rowindex={rows.length + 2}>
				<div
					class="empty-cell"
					role="gridcell"
					style:width={viewWidth ? `${viewWidth}px` : undefined}
				>
					<Callout tone="danger">
						{loadError}
						{#snippet actions()}{#if onretry}<Button size="sm" onclick={onretry}
									>{ru.common.retry}</Button
								>{/if}{/snippet}
					</Callout>
				</div>
			</div>
		{/if}
	</div>
</div>

<style>
	.mw-table {
		position: relative;
		display: flex;
		flex-direction: column;
		height: 100%;
		min-height: 0;
		border-radius: inherit;
		background: var(--surface);
		color: var(--text);
		font-size: var(--text-md);
		line-height: var(--leading-tight);
		font-variant-numeric: tabular-nums;
	}
	.scroller {
		position: relative;
		flex: 1;
		min-height: 0;
		overflow: auto;
		overscroll-behavior: contain;
	}
	/* The focus ring is drawn over the sticky header, which would cover the scroller's own outline. */
	.scroller:focus-visible {
		outline: none;
	}
	.mw-table:has(> .scroller:focus-visible)::after {
		content: '';
		position: absolute;
		inset: 0;
		z-index: calc(var(--z-sticky) + 1);
		border: 2px solid var(--focus);
		border-radius: inherit;
		pointer-events: none;
	}
	.head {
		position: sticky;
		top: 0;
		z-index: var(--z-sticky);
		min-width: var(--table-min);
		background: var(--surface-2);
		user-select: none;
	}
	.hrow,
	.row {
		display: grid;
		grid-template-columns: var(--cols);
		align-items: stretch;
		box-sizing: border-box;
		min-width: var(--table-min);
	}
	.hrow {
		height: 100%;
		border-bottom: 1px solid var(--border-strong);
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 600;
	}
	.body {
		position: relative;
		min-width: var(--table-min);
	}
	.row {
		position: absolute;
		top: 0;
		left: 0;
		width: 100%;
		border-bottom: 1px solid var(--border);
	}
	.row:hover {
		background: var(--surface-3);
	}
	.row.checked {
		background: var(--accent-soft);
	}
	.row.active {
		background: var(--accent-soft);
		box-shadow: inset 3px 0 0 var(--accent);
	}
	.row.skeleton:hover {
		background: none;
	}
	.row[data-flash='a'] {
		animation: flash-a var(--duration-flash) var(--ease-out);
	}
	.row[data-flash='b'] {
		animation: flash-b var(--duration-flash) var(--ease-out);
	}
	@keyframes flash-a {
		from {
			background: var(--accent-soft);
		}
	}
	@keyframes flash-b {
		from {
			background: var(--accent-soft);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.row[data-flash] {
			animation: none;
		}
	}
	.cell {
		display: flex;
		align-items: center;
		min-width: 0;
		box-sizing: border-box;
		padding: 0 var(--space-3);
		overflow: hidden;
	}
	.cell.end {
		justify-content: flex-end;
		text-align: end;
	}
	.cell.center {
		justify-content: center;
		text-align: center;
	}
	.cell.check {
		justify-content: center;
		padding: 0;
	}
	.cell.tail {
		padding: 0;
	}
	.text {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.hcell {
		position: relative;
		padding: 0;
	}
	.hcell > .text {
		padding: 0 var(--space-3);
	}
	.sort {
		display: flex;
		align-items: center;
		justify-content: inherit;
		gap: var(--space-1);
		width: 100%;
		height: 100%;
		min-width: 0;
		padding: 0 var(--space-3);
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: inherit;
		cursor: pointer;
	}
	.sort:hover {
		background: var(--surface-3);
		color: var(--text);
	}
	.sort:focus-visible {
		outline-offset: -2px;
	}
	.hcell[aria-sort] .sort {
		color: var(--text);
	}
	.resize {
		position: absolute;
		top: 0;
		right: 0;
		bottom: 0;
		z-index: 1;
		width: var(--space-2);
		cursor: col-resize;
		touch-action: none;
	}
	.resize::after {
		content: '';
		position: absolute;
		top: 25%;
		right: 0;
		bottom: 25%;
		width: 1px;
		background: var(--border-strong);
	}
	.resize:hover::after,
	.resize.dragging::after {
		top: 0;
		bottom: 0;
		width: 2px;
		background: var(--accent);
	}
	.hrow .tail {
		position: sticky;
		right: 0;
		justify-content: flex-end;
		padding: 0 var(--space-1);
		background: var(--surface-2);
	}
	.empty {
		min-width: var(--table-min);
	}
	/* A table wider than its window scrolls sideways: the message stays in the part that is seen. */
	.empty-cell {
		position: sticky;
		left: 0;
		box-sizing: border-box;
	}
</style>
