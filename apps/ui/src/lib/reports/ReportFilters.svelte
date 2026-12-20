<!-- Filters of the visible report. The address holds their values, including the collapsed fields. -->
<script lang="ts">
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import X from '@lucide/svelte/icons/x';
	import { untrack } from 'svelte';
	import { listDictionary } from '#lib/api/catalogs.js';
	import { listMasters } from '#lib/api/masters.js';
	import { orderValues } from '#lib/api/orders.js';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import DateRangePicker from '#lib/ui/DateRangePicker.svelte';
	import Select from '#lib/ui/Select.svelte';
	import type { PeriodKind } from '#lib/ui/period.js';
	import type { ReportView } from './view.js';

	let {
		view,
		today,
		onchange
	}: {
		view: ReportView;
		/** The enterprise's local day: «Свой период» starts from the period chosen before it. */
		today: string;
		/** A change as a function of the latest view: two quick changes do not undo each other.
		 *  `replace` — typed text rewrites the entry of the history instead of adding one. */
		onchange: (change: (v: ReportView) => ReportView, replace?: boolean) => void;
	} = $props();

	const t = ru.reports;
	const uid = $props.id();
	let extraOpen = $state(false);
	const activeExtra = $derived(
		(
			[
				{ field: 'deviceType', label: t.deviceType, value: view.deviceType },
				{ field: 'brand', label: t.brand, value: view.brand },
				{ field: 'source', label: t.source, value: view.source }
			] as const
		).filter((item) => item.value)
	);
	/** A pause after the last key before the typed text becomes a filter. */
	const TYPING_MS = 500;
	/** На складе ноль означает «Без точки». */
	const ANY = -1;
	const ANY_SOURCE = '';
	const SUGGEST_MS = 150;

	function removeExtra(field: 'deviceType' | 'brand' | 'source', button: HTMLButtonElement) {
		if (button === document.activeElement) {
			const next =
				button.nextElementSibling ??
				button.previousElementSibling ??
				document.getElementById(`${uid}-more`);
			if (next instanceof HTMLElement) next.focus();
		}
		onchange((v) => ({ ...v, [field]: undefined }));
	}

	function changePeriod(period: PeriodKind, from: string | null, to: string | null) {
		onchange((v) => ({ ...v, period, from, to }));
	}

	// The masters (the disabled ones too: old orders have them) and the sources of clients.
	let masters = $state.raw<{ value: number; label: string }[]>([]);
	let sources = $state.raw<{ value: string; label: string }[]>([]);
	const orders = $derived(view.tab === 'orders');
	$effect(() => {
		if (!orders) return;
		let current = true;
		listMasters().then(
			(list) => {
				if (current) masters = list.map((m) => ({ value: m.id, label: m.display_name }));
			},
			// Without them the filter is «Любой».
			() => {}
		);
		listDictionary('client_source').then(
			(list) => {
				if (current) sources = list.map((s) => ({ value: s.value, label: s.value }));
			},
			() => {}
		);
		return () => {
			current = false;
		};
	});
	// A bookmarked filter stays visible and can be cleared even if its catalog item is gone.
	function choices(
		items: { value: number; label: string }[],
		id: number | undefined,
		all: string,
		fallback: (id: number) => string
	) {
		const options = [{ value: ANY, label: all }, ...items];
		if (id !== undefined && !items.some((item) => item.value === id)) {
			options.push({ value: id, label: fallback(id) });
		}
		return options;
	}
	const masterItems = $derived(
		choices(masters, view.masterUserId, t.anyMaster, ru.fields.masterNumber)
	);
	const pointItems = $derived(
		choices(
			[
				...app.points
					.filter((p) => !p.archived || p.id === view.servicePointId || view.tab === 'stock')
					.map((p) => ({
						value: p.id,
						label: p.archived ? ru.order.pointArchived(p.name) : p.name
					})),
				...(view.tab === 'stock' ? [{ value: 0, label: ru.stock.map.noPoint }] : [])
			],
			view.servicePointId,
			t.anyPoint,
			ru.order.pointNumber
		)
	);
	const sourceItems = $derived([
		{ value: ANY_SOURCE, label: t.anySource },
		...sources,
		// A source of the address that the dictionary no longer has stays a choice.
		...(view.source && !sources.some((s) => s.value === view.source)
			? [{ value: view.source, label: view.source }]
			: [])
	]);
	/** What is typed in a text filter: it becomes the view after a pause, at Enter, a choice or a blur. */
	function typed(field: 'deviceType' | 'brand', valueField: 'device_type' | 'brand') {
		let text = $state(view[field] ?? '');
		let items = $state.raw<{ value: string }[]>([]);
		let timer: ReturnType<typeof setTimeout> | undefined;
		let seq = 0;
		// Back or forward in the history changes the filter under the field; what was typed meanwhile and not
		// yet applied stays unless the filter itself changed.
		let seen = view[field];
		let sent: string | undefined | null = null;
		$effect(() => {
			const next = view[field];
			if (next === seen) return;
			seen = next;
			const own = next === sent;
			sent = null;
			if (own) return;
			clearTimeout(timer);
			untrack(() => (text = next ?? ''));
		});
		// Suggestions of the orders' list: the same source as its filters.
		$effect(() => {
			if (view.tab === 'handoffs' ? field !== 'deviceType' : !orders || !extraOpen) return;
			const query = text.trim();
			const mine = ++seq;
			const id = setTimeout(() => {
				orderValues(valueField, query).then(
					(values) => {
						if (mine === seq) items = values.map((value) => ({ value }));
					},
					() => {}
				);
			}, SUGGEST_MS);
			return () => {
				clearTimeout(id);
				seq++;
			};
		});
		$effect(() => () => clearTimeout(timer));
		function apply() {
			clearTimeout(timer);
			const value = text.trim() || undefined;
			if (value === view[field]) return;
			sent = value;
			onchange((v) => ({ ...v, [field]: value }), true);
		}
		return {
			get text() {
				return text;
			},
			set text(v: string) {
				text = v;
				clearTimeout(timer);
				timer = setTimeout(apply, TYPING_MS);
			},
			get items() {
				return items;
			},
			apply
		};
	}
	const deviceType = typed('deviceType', 'device_type');
	const brand = typed('brand', 'brand');
</script>

<div class="filters" role="group" aria-label={t.filters}>
	<div class="toolbar">
		<div class="period">
			<DateRangePicker
				title={ru.period.reportTitle}
				kind={view.period}
				from={view.from}
				to={view.to}
				{today}
				onchange={changePeriod}
			/>
		</div>
		{#if orders || view.tab === 'handoffs' || pointItems.length > 1}
			<div class="choice">
				<Select
					ariaLabel={t.point}
					items={pointItems}
					disabled={pointItems.length === 1}
					bind:value={
						() => view.servicePointId ?? ANY,
						(id) =>
							onchange((v) => ({
								...v,
								servicePointId: id === ANY ? undefined : (id ?? undefined)
							}))
					}
				/>
			</div>
		{/if}
		{#if view.tab === 'handoffs'}
			<div class="choice device">
				<Combobox
					label={t.deviceType}
					placeholder={t.anyDevice}
					items={deviceType.items}
					bind:value={deviceType.text}
					onselect={deviceType.apply}
					onenter={deviceType.apply}
					onblur={deviceType.apply}
				/>
			</div>
		{/if}
		{#if view.tab === 'orders'}
			<div class="choice">
				<Select
					ariaLabel={t.master}
					items={masterItems}
					bind:value={
						() => view.masterUserId ?? ANY,
						(id) =>
							onchange((v) => ({ ...v, masterUserId: id === ANY ? undefined : (id ?? undefined) }))
					}
				/>
			</div>
			<Button
				icon={SlidersHorizontal}
				id={`${uid}-more`}
				aria-controls={uid}
				aria-expanded={extraOpen}
				onclick={() => (extraOpen = !extraOpen)}
				>{t.moreFilters}{#if activeExtra.length}
					· {activeExtra.length}{/if}</Button
			>
		{/if}
	</div>
	{#if view.period === 'custom' && view.from && view.to && view.to < view.from}
		<span class="period-error" role="alert">{ru.period.reversed}</span>
	{/if}
	{#if view.tab === 'orders'}
		<div id={uid} hidden={!extraOpen}>
			{#if extraOpen}
				<div class="extra">
					<Combobox
						label={t.deviceType}
						items={deviceType.items}
						bind:value={deviceType.text}
						onselect={deviceType.apply}
						onenter={deviceType.apply}
						onblur={deviceType.apply}
					/>
					<Combobox
						label={t.brand}
						items={brand.items}
						bind:value={brand.text}
						onselect={brand.apply}
						onenter={brand.apply}
						onblur={brand.apply}
					/>
					<Select
						label={t.source}
						items={sourceItems}
						bind:value={
							() => view.source ?? ANY_SOURCE,
							(value) => onchange((v) => ({ ...v, source: value || undefined }))
						}
					/>
				</div>
			{/if}
		</div>
		{#if activeExtra.length}
			<div class="active" role="group" aria-label={t.activeFilters}>
				{#each activeExtra as item (item.field)}
					<button
						type="button"
						class="chip"
						aria-label={t.removeFilter(item.label, item.value ?? '')}
						onclick={(event) => removeExtra(item.field, event.currentTarget)}
					>
						<span>{item.label}: {item.value}</span><X size={14} aria-hidden="true" />
					</button>
				{/each}
			</div>
		{/if}
	{/if}
</div>

<style>
	.filters {
		display: grid;
		gap: var(--space-3);
		padding-bottom: var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.toolbar,
	.extra,
	.active {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.choice {
		width: 17ch;
		min-width: 0;
	}
	.device {
		width: 21ch;
	}
	.device :global(.head) {
		position: absolute;
		clip-path: inset(50%);
	}
	.period {
		min-width: 0;
		max-width: 100%;
	}
	.period-error {
		font-size: var(--text-sm);
		color: var(--danger-text);
	}
	.extra {
		align-items: flex-start;
	}
	.extra > :global(.field) {
		width: 24ch;
		max-width: 100%;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--control-sm);
		max-width: 100%;
		padding: 0 var(--space-2);
		border: 1px solid var(--accent);
		border-radius: var(--radius-full);
		background: var(--accent-soft);
		color: var(--accent-text);
		font: inherit;
		font-size: var(--text-sm);
		cursor: pointer;
	}
	.chip span {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.chip :global(svg) {
		flex: none;
	}
	:global([data-width='xs']) .toolbar {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	:global([data-width='xs']) .period {
		grid-column: 1 / -1;
	}
	:global([data-width='xs']) .choice,
	:global([data-width='xs']) .extra > :global(.field) {
		width: 100%;
	}
</style>
