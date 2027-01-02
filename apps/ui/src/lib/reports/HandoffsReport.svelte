<script lang="ts">
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { reportMenu } from '#lib/context-menu/reports.js';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import ArrowDownLeft from '@lucide/svelte/icons/arrow-down-left';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import ArrowUpRight from '@lucide/svelte/icons/arrow-up-right';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import { untrack } from 'svelte';
	import { resolve } from '$app/paths';
	import type { HandoffDetailsQuery } from '$api/HandoffDetailsQuery';
	import type { HandoffReport } from '$api/HandoffReport';
	import type { HandoffRow } from '$api/HandoffRow';
	import type { HandoffSide } from '$api/HandoffSide';
	import { errorReason } from '#lib/api/client.js';
	import { handoffReport, handoffDetails } from '#lib/api/reports.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { formatFull } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { handoffOrdersHref, handoffPersonKey, handoffPersonLabels } from '#lib/orders/view.js';
	import Avatar from '#lib/ui/Avatar.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import { handoffQuery, reportViewToSearch, type HandoffColumn, type ReportView } from './view.js';

	let {
		view,
		today,
		revision = 0,
		onchange,
		onorder
	}: {
		view: ReportView;
		today: string;
		revision?: number;
		onchange: (change: (v: ReportView) => ReportView, replace?: boolean) => void;
		onorder: (id: number, ids: number[]) => void;
	} = $props();

	const t = ru.reports;
	const uid = $props.id();
	const pageSize = 5;
	const columns = [
		{ key: 'name', label: t.employee },
		{ key: 'received', label: t.receivedCount },
		{ key: 'issued', label: t.issuedCount }
	] as const;
	const query = $derived(handoffQuery(view, today));
	const key = $derived(JSON.stringify(query));
	const currentRevision = $derived(revision);
	let summaryRevision = $state(0);
	let summary = $state.raw<{ key: string; data: HandoffReport } | null>(null);
	let error = $state<string | null>(null);
	let refresh = $state(0);
	const report = $derived(summary?.key === key ? summary.data : null);

	$effect(() => {
		const current = key;
		const requestedRevision = currentRevision;
		void refresh;
		const controller = new AbortController();
		error = null;
		handoffReport(
			untrack(() => query),
			controller.signal
		).then(
			(data) => {
				if (controller.signal.aborted) return;
				summary = { key: current, data };
				summaryRevision = requestedRevision;
			},
			(cause) => {
				if (controller.signal.aborted) return;
				summary = null;
				error = errorReason(cause);
			}
		);
		return () => controller.abort();
	});

	const sort = $derived(view.handoffSort ?? ({ columnId: 'received', descending: true } as const));
	const rows = $derived(
		(report?.rows ?? []).toSorted((a, b) => {
			const byName = a.person.name.localeCompare(b.person.name, 'ru');
			const field = sort.columnId;
			const result = field === 'name' ? byName : a[field] - b[field];
			return (
				(sort.descending ? -result : result) ||
				byName ||
				(a.person.user_id ?? 0) - (b.person.user_id ?? 0)
			);
		})
	);
	const labels = $derived(handoffPersonLabels(rows.map((row) => row.person)));
	const selected = $derived(
		rows.find((row) => handoffPersonKey(row.person) === view.person) ?? rows[0]
	);
	const person = $derived(selected && handoffPersonKey(selected.person));
	const total = $derived(
		!selected
			? 0
			: view.side === 'issue'
				? selected.issued
				: view.side === 'intake'
					? selected.received
					: selected.received + selected.issued
	);
	const pages = $derived(Math.max(1, Math.ceil(total / pageSize)));
	const page = $derived(view.person === person ? Math.min(view.handoffPage ?? 1, pages) : 1);

	// Когда пропали сотрудник или последняя страница, исправляем и сохранённый адрес.
	$effect(() => {
		if (!report || (view.person === person && (view.handoffPage ?? 1) === page)) return;
		const current = person;
		const handoffPage = page > 1 ? page : undefined;
		untrack(() => onchange((v) => ({ ...v, person: current, handoffPage }), true));
	});

	function sortBy(columnId: HandoffColumn) {
		const descending = sort.columnId === columnId ? !sort.descending : columnId !== 'name';
		onchange((v) => ({ ...v, person, handoffSort: { columnId, descending } }));
	}
	function selectPerson(next: string) {
		if (next !== person) onchange((v) => ({ ...v, person: next, handoffPage: undefined }));
	}
	function selectSide(side: HandoffSide | 'all') {
		onchange((v) => ({
			...v,
			person,
			side: side === 'all' ? undefined : side,
			handoffPage: undefined
		}));
	}
	function changePage(next: number) {
		onchange((v) => ({ ...v, person, handoffPage: next > 1 ? next : undefined }));
	}

	const selection = $derived<HandoffDetailsQuery | null>(
		person ? { ...query, person, ...(view.side ? { side: view.side } : {}) } : null
	);
	const pageKey = $derived(selection && JSON.stringify([selection, page]));
	let loadedPage = $state<string | null>(null);
	const details = createPagedList<HandoffRow, HandoffDetailsQuery & { page: number }>(
		async ({ page, ...filter }, signal) => {
			const data = await handoffDetails(
				{ ...filter, limit: pageSize, offset: (page - 1) * pageSize },
				signal
			);
			if (!signal?.aborted) {
				loadedPage = pageKey;
				// Между итогами и страницей на другом рабочем месте могли оформить или отменить выдачу.
				if (data.total !== total) refresh++;
			}
			return data;
		}
	);
	function requestPage() {
		if (selection) details.load({ ...selection, page });
	}
	$effect(() => {
		// Итоги могут сменить выбранного сотрудника или убрать последнюю страницу.
		if (!pageKey || summaryRevision !== currentRevision) return;
		untrack(requestPage);
		return () => details.dispose();
	});

	function openOrder(row: HandoffRow) {
		document.getElementById(`${uid}-event-${row.id}`)?.focus({ preventScroll: true });
		onorder(row.order_id, [...new Set(details.rows.map((item) => item.order_id))]);
	}
</script>

{#if error}
	<p role="alert">{t.loadFailed}. {error}</p>
	<Button onclick={() => refresh++}>{ru.common.retry}</Button>
{:else if !report}
	<Skeleton height="8rem" radius="md" />
{:else if selected && selection}
	<div class="columns">
		<Card padding="none">
			<header>
				<h2>{t.employees} <span class="count num">{rows.length}</span></h2>
				<HelpHint title={t.handoffs} text={t.handoffHelp} />
			</header>
			<div class="scroll">
				<table aria-label={t.employees}>
					<thead>
						<tr>
							{#each columns as col (col.key)}
								{@const active = sort.columnId === col.key}
								<th
									scope="col"
									aria-sort={active ? (sort.descending ? 'descending' : 'ascending') : undefined}
								>
									<button type="button" class="sort" onclick={() => sortBy(col.key)}>
										{col.label}
										{#if active}
											{#if sort.descending}<ArrowDown size={14} aria-hidden="true" />{:else}<ArrowUp
													size={14}
													aria-hidden="true"
												/>{/if}
										{/if}
									</button>
								</th>
							{/each}
						</tr>
					</thead>
					<tbody>
						{#each rows as row (handoffPersonKey(row.person))}
							{@const id = handoffPersonKey(row.person)}
							{@const label = labels.get(id)}
							<tr
								class:chosen={id === person}
								use:rowMenu={(target) =>
									reportMenu(target, { details: { run: () => selectPerson(id) } })}
							>
								<th scope="row">
									<button
										type="button"
										class="employee"
										aria-label={label}
										aria-pressed={id === person}
										onclick={() => selectPerson(id)}
									>
										<span aria-hidden="true"><Avatar name={row.person.name} /></span>
										<span>{label}</span>
									</button>
								</th>
								<td class="num">{row.received}</td>
								<td class="num">{row.issued}</td>
							</tr>
						{/each}
					</tbody>
					<tfoot>
						<tr>
							<th scope="row">{t.total}</th>
							<td class="num">{report.received}</td>
							<td class="num">{report.issued}</td>
						</tr>
					</tfoot>
				</table>
			</div>
		</Card>
		<Card padding="none">
			<section aria-label={t.employeeActions}>
				<header>
					<h2>{labels.get(selection.person)}</h2>
					<a href={resolve(handoffOrdersHref(selection, `/reports?${reportViewToSearch(view)}`))}
						>{t.orders}<ArrowUpRight size={14} aria-hidden="true" /></a
					>
				</header>
				<div class="sides">
					<SegmentedControl
						label={t.actions}
						options={[
							{ value: 'all', label: `${t.all} ${selected.received + selected.issued}` },
							{ value: 'intake', label: `${t.intake} ${selected.received}` },
							{ value: 'issue', label: `${t.issue} ${selected.issued}` }
						]}
						bind:value={() => view.side ?? 'all', selectSide}
					/>
				</div>
				{#if details.error}
					<div class="message">
						<p role="alert">{t.detailsFailed} {errorReason(details.error)}</p>
						<Button onclick={requestPage}>{ru.common.retry}</Button>
					</div>
				{:else if loadedPage !== pageKey}
					<p class="message" role="status">{ru.common.loading}</p>
				{:else if !details.rows.length}
					<p class="message">{t.noActions}</p>
				{:else}
					<ul aria-label={t.actions} aria-busy={details.loading}>
						{#each details.rows as row (row.id)}
							<li
								use:rowMenu={(target) =>
									reportMenu(target, { order: { run: () => openOrder(row) } })}
							>
								<button
									type="button"
									class="operation"
									class:issue={row.kind === 'issue'}
									id="{uid}-event-{row.id}"
									onclick={() => openOrder(row)}
								>
									<span class="icon">
										{#if row.kind === 'issue'}<ArrowUpRight
												size={16}
												aria-hidden="true"
											/>{:else}<ArrowDownLeft size={16} aria-hidden="true" />{/if}
									</span>
									<span class="device">
										<strong data-menu-column="device">{row.device}</strong>
										<span>
											<span class="kind" data-menu-column="kind">{t[row.kind]}</span> ·
											<span data-menu-column="order">{t.orderNumber(row.order_id)}</span> ·
											<span data-menu-column="at">{formatFull(row.at)}</span>
										</span>
									</span>
									<ChevronRight size={16} aria-hidden="true" />
								</button>
							</li>
						{/each}
					</ul>
					<footer class="num">
						<span
							>{t.pageRange(
								(page - 1) * pageSize + 1,
								Math.min(page * pageSize, details.total),
								details.total
							)}</span
						>
						<IconButton
							size="sm"
							label={t.previousPage}
							icon={ChevronLeft}
							disabled={page === 1}
							onclick={() => changePage(page - 1)}
						/>
						<span>{page} / {pages}</span>
						<IconButton
							size="sm"
							label={t.nextPage}
							icon={ChevronRight}
							disabled={page >= pages}
							onclick={() => changePage(page + 1)}
						/>
					</footer>
				{/if}
			</section>
		</Card>
	</div>
{:else}
	<EmptyState title={t.handoffEmpty} />
{/if}

<style>
	.columns {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1.08fr);
		gap: var(--space-4);
		align-items: start;
	}
	:global([data-width='xs']) .columns,
	:global([data-width='sm']) .columns {
		grid-template-columns: minmax(0, 1fr);
	}
	.columns > :global(.card) {
		overflow: hidden;
	}
	header,
	footer,
	a,
	button {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	header {
		justify-content: space-between;
		min-height: var(--control-lg);
		padding: var(--space-2) var(--space-4);
	}
	h2 {
		margin: 0;
		font-size: var(--text-lg);
		overflow-wrap: anywhere;
	}
	.count,
	a,
	footer,
	.device {
		color: var(--text-3);
		font-size: var(--text-sm);
		font-weight: 400;
	}
	.count {
		margin-left: var(--space-1);
	}
	a {
		color: var(--text-2);
		text-decoration: none;
		min-height: var(--control-md);
	}
	a:hover {
		text-decoration: underline;
		color: var(--accent-text);
	}
	button {
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		color: inherit;
		text-align: left;
		cursor: pointer;
	}
	button:focus-visible {
		outline-offset: calc(-1 * var(--space-1));
	}
	.scroll {
		overflow: auto;
		max-height: 55dvh;
	}
	table {
		width: 100%;
		border-spacing: 0;
	}
	tr {
		position: relative;
	}
	th,
	td {
		text-align: right;
		padding: 0 var(--space-4);
		border-top: 1px solid var(--border);
	}
	th:first-child {
		text-align: left;
		width: 100%;
	}
	thead th,
	tfoot {
		position: sticky;
		z-index: 1;
		background: var(--surface-2);
	}
	thead th {
		top: 0;
		padding: 0;
		color: var(--text-2);
		font-weight: 500;
		font-size: var(--text-sm);
	}
	tfoot {
		bottom: 0;
		font-weight: 600;
	}
	tfoot td,
	tfoot th {
		padding-block: var(--space-3);
	}
	.sort {
		gap: var(--space-0-5);
		min-height: var(--control-md);
		width: 100%;
		padding-inline: var(--space-4);
	}
	.sort:hover {
		color: var(--accent-text);
	}
	.employee {
		font-weight: 500;
		padding-block: var(--space-3);
		overflow-wrap: anywhere;
	}
	.employee::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	tbody tr:hover,
	.operation:hover,
	.operation:focus-visible {
		background: var(--surface-2);
	}
	tbody .chosen,
	tbody .chosen:hover {
		background: var(--accent-soft);
	}
	.chosen th {
		box-shadow: inset var(--space-1) 0 var(--accent);
		color: var(--accent-text);
	}
	tr:nth-child(5n + 2) :global(.avatar) {
		background: var(--st-violet-bg);
		color: var(--st-violet-fg);
	}
	tr:nth-child(5n + 3) :global(.avatar) {
		background: var(--info-soft);
		color: var(--info-text);
	}
	tr:nth-child(5n + 4) :global(.avatar) {
		background: var(--warning-soft);
		color: var(--warning-text);
	}
	tr:nth-child(5n + 5) :global(.avatar) {
		background: var(--st-red-bg);
		color: var(--st-red-fg);
	}
	.sides {
		padding: 0 var(--space-3) var(--space-2);
	}
	.sides :global(.seg) {
		display: flex;
	}
	.sides :global(label) {
		flex: 1;
		justify-content: center;
		padding-inline: var(--space-1);
	}
	.message {
		margin: var(--space-3);
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
	}
	li + li,
	footer {
		border-top: 1px solid var(--border);
	}
	.operation {
		width: 100%;
		padding: var(--space-2) var(--space-3);
		color: var(--text-3);
		gap: var(--space-3);
	}
	.icon {
		flex: none;
		display: grid;
		place-items: center;
		width: var(--control-md);
		height: var(--control-md);
		border-radius: var(--radius-md);
		background: var(--accent-soft);
	}
	.icon,
	.kind {
		color: var(--accent-text);
	}
	.issue .icon {
		background: var(--info-soft);
	}
	.issue .icon,
	.issue .kind {
		color: var(--info-text);
	}
	.device {
		flex: 1;
		display: grid;
		gap: var(--space-0-5);
		overflow-wrap: anywhere;
	}
	.device strong {
		font-weight: 500;
		font-size: var(--text-md);
		color: var(--text);
	}
	footer {
		padding: var(--space-2) var(--space-3);
	}
	footer span:first-child {
		margin-right: auto;
	}
	:global([data-width='xs']) th,
	:global([data-width='xs']) td,
	:global([data-width='xs']) .sort {
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) thead th {
		padding: 0;
	}
	:global([data-width='xs']) .sides :global(label) {
		font-size: var(--text-sm);
	}
</style>
