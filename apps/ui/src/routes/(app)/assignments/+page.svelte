<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { assignmentMenu } from '#lib/context-menu/work.js';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import ClipboardList from '@lucide/svelte/icons/clipboard-list';
	import Clock from '@lucide/svelte/icons/clock';
	import Flag from '@lucide/svelte/icons/flag';
	import Paperclip from '@lucide/svelte/icons/paperclip';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Plus from '@lucide/svelte/icons/plus';
	import type { Assignment } from '$api/Assignment';
	import type { AssignmentListQuery } from '$api/AssignmentListQuery';
	import type { AssignmentNotice } from '$api/AssignmentNotice';
	import type { AssignmentPeriod } from '$api/AssignmentPeriod';
	import type { AssignmentScope } from '$api/AssignmentScope';
	import {
		getAssignment,
		getAssignmentNotice,
		listAssignments,
		markAssignment
	} from '#lib/api/assignments.js';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import AssignmentCard from '#lib/assignments/AssignmentCard.svelte';
	import AssignmentDialog from '#lib/assignments/AssignmentDialog.svelte';
	import NoticeDialog from '#lib/assignments/NoticeDialog.svelte';
	import {
		assignedTo,
		assignmentGroups,
		assignmentViewToSearch,
		readAssignmentView,
		type AssignmentView
	} from '#lib/assignments/view.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatFull, formatRelative } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import VisuallyHidden from '#lib/ui/VisuallyHidden.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const canUse = $derived(app.can('assignments_use'));
	const view = $derived(readAssignmentView(page.url.searchParams));
	let pending: AssignmentView | null = null;
	function navigate(next: Partial<AssignmentView>) {
		const target = { ...(pending ?? view), ...next };
		const search = assignmentViewToSearch(target);
		pending = target;
		return goto(search ? resolve(`assignments?${search}`) : resolve('assignments'), {
			reset: false
		}).finally(() => {
			if (pending === target) pending = null;
		});
	}
	const scopes: { value: AssignmentScope; label: string }[] = [
		{ value: 'mine', label: 'Мне' },
		{ value: 'given', label: 'Я поручил' },
		{ value: 'all', label: 'Все' }
	];
	const periods: { value: AssignmentPeriod; label: string }[] = [
		{ value: 'any', label: 'Все сроки' },
		{ value: 'today', label: 'На сегодня' },
		{ value: 'overdue', label: 'Просроченные' }
	];

	const query = $derived({ scope: view.scope, period: view.period, urgent: view.urgent });
	const queryKey = $derived(JSON.stringify(query));
	let disposed = false;
	const list = createPagedList<Assignment, AssignmentListQuery>(listAssignments);
	onDestroy(() => {
		disposed = true;
		list.dispose();
	});
	$effect(() => {
		void queryKey;
		if (canUse) untrack(() => list.load(query));
	});

	let selected = $state.raw<Assignment | null>(null);
	let cardError = $state('');
	let refresh = $state(0);
	let notice = $state.raw<AssignmentNotice | null>(null);
	let noticeError = $state('');
	let newOpen = $state(false);
	let example = $state.raw<Assignment | null>(null);
	let card = $state<ReturnType<typeof AssignmentCard>>();
	function newTask(source: Assignment | null = null) {
		example = source;
		newOpen = true;
	}
	function menu(row: Assignment) {
		return {
			...assignmentMenu(row, {
				open: () => navigate({ assignment: row.id }),
				steps: async () => {
					await navigate({ assignment: row.id });
					await tick();
					card?.focusSteps(row.id);
				},
				mark: () => markSimple(row, !row.done),
				busy: marking !== null,
				duplicate: () => newTask(row)
			}),
			valid: () => list.rows.some((item) => item.id === row.id && item.version === row.version)
		};
	}
	let noticeOpen = $state(false);
	let marking = $state<{ id: number; done: boolean } | null>(null);
	const selectedId = $derived(view.assignment);
	const groups = $derived(assignmentGroups(list.rows, serverClock.now()));
	const showList = $derived(!display.narrow || selectedId === null);

	function refreshBoard() {
		if (disposed || !canUse || document.hidden) return;
		list.refresh();
		refresh++;
	}
	onMount(() => {
		const timer = setInterval(refreshBoard, 60_000);
		window.addEventListener('focus', refreshBoard);
		document.addEventListener('visibilitychange', refreshBoard);
		return () => {
			clearInterval(timer);
			window.removeEventListener('focus', refreshBoard);
			document.removeEventListener('visibilitychange', refreshBoard);
		};
	});

	$effect(() => {
		void refresh;
		if (!canUse) return;
		const ctl = new AbortController();
		getAssignmentNotice(ctl.signal).then(
			(result) => {
				if (!ctl.signal.aborted) {
					if (!notice || result.version >= notice.version) notice = result;
					noticeError = '';
				}
			},
			(e) => {
				if (!ctl.signal.aborted) noticeError = errorReason(e);
			}
		);
		return () => ctl.abort();
	});
	$effect(() => {
		const id = selectedId;
		void refresh;
		if (!canUse || id === null) return;
		const ctl = new AbortController();
		untrack(() => {
			if (selected?.id !== id) selected = list.rows.find((r) => r.id === id) ?? null;
			cardError = '';
		});
		getAssignment(id, ctl.signal).then(
			(record) => {
				if (!ctl.signal.aborted && (selected?.id !== id || selected.version <= record.version))
					selected = record;
			},
			(e) => {
				if (!ctl.signal.aborted) cardError = errorReason(e);
			}
		);
		return () => ctl.abort();
	});

	function changed(record: Assignment) {
		list.update(record.id, (row) => (row.version <= record.version ? record : undefined));
		if (selectedId === record.id && (!selected || selected.version <= record.version))
			selected = record;
		refreshBoard();
	}
	async function markSimple(row: Assignment, done: boolean) {
		if (marking !== null) return;
		marking = { id: row.id, done };
		try {
			changed(await markAssignment(row.id, done));
		} catch (e) {
			toast.show({ message: errorReason(e), tone: 'danger' });
		} finally {
			marking = null;
		}
	}
	function created(record: Assignment) {
		if (disposed) return;
		selected = record;
		refreshBoard();
		navigate({ scope: 'given', period: 'any', urgent: false, assignment: record.id });
	}
</script>

<svelte:head><title>Поручения</title></svelte:head>
{#if !canUse}
	<EmptyState title="Нет доступа к поручениям" />
{:else}
	<div class="board">
		{#if showList}
			<header class="head">
				<h1>Поручения</h1>
				<div class="actions">
					{#if notice && !notice.text}
						<Button variant="ghost" icon={Paperclip} onclick={() => (noticeOpen = true)}
							>Закрепить объявление</Button
						>
					{/if}
					<Button variant="primary" icon={Plus} onclick={() => newTask()}>Дать поручение</Button>
				</div>
			</header>
			{#if notice?.text}
				<div class="notice">
					<Paperclip size={16} aria-hidden="true" />
					<span>{notice.text}</span>
					<IconButton
						label="Изменить объявление"
						icon={Pencil}
						onclick={() => (noticeOpen = true)}
					/>
				</div>
			{/if}
			{#if noticeError}
				<div role="alert">
					Объявление для смены: {noticeError}
					<Button size="sm" onclick={() => refresh++}>{ru.common.retry}</Button>
				</div>
			{/if}
			<div class="filters">
				<SegmentedControl
					options={scopes}
					label="Чьи поручения"
					bind:value={() => view.scope, (scope) => navigate({ scope, assignment: null })}
				/>
				<SegmentedControl
					options={periods}
					label="Срок поручения"
					bind:value={() => view.period, (period) => navigate({ period, assignment: null })}
				/>
				<Checkbox
					label="Срочные"
					bind:checked={() => view.urgent, (urgent) => navigate({ urgent, assignment: null })}
				/>
			</div>
		{/if}
		<div class="columns" class:split={showList && selectedId !== null}>
			{#if showList}
				<section class="list" aria-label="Список поручений">
					{#if list.rows.length}
						<div class="grid labels" aria-hidden="true">
							<span>Поручение</span><span>Исполнители</span><span>Крайний срок</span>
						</div>
						{#each groups as group (group.label)}
							<div class="group"><h2>{group.label}</h2></div>
							{#each group.items as row (row.id)}
								{@const prefix = 'assignment-' + row.id}
								{@const description = [
									row.urgent && prefix + '-urgent',
									row.steps.length && prefix + '-steps',
									prefix + '-person',
									prefix + '-due'
								]
									.filter(Boolean)
									.join(' ')}
								<div
									class="row"
									class:selected={selectedId === row.id}
									use:rowMenu={() => menu(row)}
								>
									{#if row.steps.length === 0 && row.can_complete}
										<input
											type="checkbox"
											class="quick-check"
											aria-label={`Выполнено: ${row.title}`}
											checked={marking?.id === row.id ? marking.done : row.done}
											disabled={marking !== null}
											onchange={(event) => void markSimple(row, event.currentTarget.checked)}
										/>
									{:else}
										<ClipboardList class="row-icon" size={16} aria-hidden="true" />
									{/if}
									<button
										type="button"
										class="grid row-button"
										aria-label={row.title}
										aria-describedby={description}
										aria-pressed={selectedId === row.id}
										onclick={() => navigate({ assignment: row.id })}
									>
										<span class="subject" data-menu-column="subject"
											><strong>{row.title}</strong>
											{#if row.urgent}<Badge tone="warning"
													><Flag size={14} aria-hidden="true" />
													<span id={prefix + '-urgent'}>Срочно</span></Badge
												>{/if}
											{#if row.steps.length}<small id={prefix + '-steps'}
													>{row.steps.filter((s) => s.done).length} из {row.steps.length}</small
												>{/if}
										</span>
										<span class="person" data-menu-column="person" id={prefix + '-person'}
											>{assignedTo(row)}</span
										>
										<span
											data-menu-column="due"
											id={prefix + '-due'}
											class="due"
											class:late={row.overdue}
											title={row.due_at ? formatFull(row.due_at) : undefined}
										>
											{#if row.overdue}<Clock size={14} aria-hidden="true" /><VisuallyHidden
													>Просрочено</VisuallyHidden
												>{/if}
											{row.due_at ? formatRelative(row.due_at, serverClock.now()) : 'Без срока'}
										</span>
									</button>
								</div>
							{/each}
						{/each}
					{:else if list.loading}<div class="more"><Spinner /></div>
					{:else if !list.error}<EmptyState
							icon={ClipboardList}
							title={view.period !== 'any' || view.urgent
								? 'Нет поручений с такими условиями'
								: 'Поручений пока нет'}
						/>{/if}
					{#if list.error}
						<div class="more" role="alert">
							{list.error.message}
							<Button
								size="sm"
								onclick={() => (list.rows.length ? list.loadMore() : list.load(query))}
								>{ru.common.retry}</Button
							>
						</div>
					{:else if list.rows.length && list.rows.length < list.total}
						<div class="more">
							<Button busy={list.loading} onclick={() => list.loadMore()}>Показать ещё</Button>
						</div>
					{/if}
				</section>
			{/if}
			{#if selectedId !== null}
				{#if cardError}
					<div role="alert" class="card-error">
						{cardError}
						<Button size="sm" onclick={() => refresh++}>{ru.common.retry}</Button>
						<Button size="sm" onclick={() => navigate({ assignment: null })}
							>К списку поручений</Button
						>
					</div>
				{:else if selected?.id === selectedId}
					{#key selectedId}<AssignmentCard
							bind:this={card}
							item={selected}
							onchanged={changed}
							onclose={() => navigate({ assignment: null })}
						/>{/key}
				{:else}<div class="more"><Spinner /></div>{/if}
			{/if}
		</div>
	</div>
	<AssignmentDialog bind:open={newOpen} {example} oncreated={created} />
	{#if notice}<NoticeDialog
			bind:open={noticeOpen}
			{notice}
			onsaved={(value) => (notice = value)}
		/>{/if}
{/if}

<style>
	.board {
		padding: var(--space-5);
		display: grid;
		align-content: start;
		gap: var(--space-4);
		min-width: 0;
	}
	.head,
	.actions,
	.filters,
	.notice,
	.group,
	.more,
	.card-error {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.head {
		justify-content: space-between;
	}
	h1,
	h2 {
		margin: 0;
	}
	h1 {
		font-size: var(--text-2xl);
		line-height: var(--leading-tight);
	}
	.notice {
		padding: var(--space-1) var(--space-3);
		color: var(--warning-text);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--warning-soft);
		flex-wrap: nowrap;
	}
	.notice span {
		flex: 1;
		min-width: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.filters {
		gap: var(--space-3);
	}
	.columns {
		display: grid;
		align-items: start;
		gap: var(--space-3);
		min-width: 0;
	}
	.columns.split {
		grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
	}
	.list {
		min-width: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		overflow: hidden;
		background: var(--surface);
	}
	.grid {
		display: grid;
		grid-template-columns: minmax(0, 1.8fr) minmax(0, 1fr) minmax(0, 1fr);
		gap: var(--space-3);
		align-items: center;
	}
	.labels {
		padding: var(--space-3) var(--space-3) var(--space-3) var(--space-10);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.group {
		border-block: 1px solid var(--border);
		padding: var(--space-2) var(--space-3);
		background: var(--surface-2);
	}
	h2 {
		font-size: var(--text-md);
		font-weight: 600;
	}
	.row {
		display: flex;
		padding-inline-start: var(--space-3);
		gap: var(--space-2);
		align-items: center;
		border-inline-start: var(--space-0-5) solid transparent;
	}
	.row + .row {
		border-top: 1px solid var(--border);
	}
	.row:hover {
		background: var(--surface-2);
	}
	.row.selected {
		background: var(--accent-soft);
		border-inline-start-color: var(--accent);
	}
	.quick-check {
		accent-color: var(--accent);
		margin: 0;
		width: var(--space-4);
		height: var(--space-4);
		flex: none;
		cursor: pointer;
	}
	.row :global(.row-icon) {
		color: var(--text-3);
		flex: none;
	}
	.row-button {
		cursor: pointer;
		min-width: 0;
		flex: 1;
		border: 0;
		background: transparent;
		padding: var(--space-2) var(--space-3) var(--space-2) 0;
		min-height: var(--control-lg);
		color: var(--text);
		font: inherit;
		text-align: start;
		overflow-wrap: anywhere;
	}
	.row-button:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.subject,
	.due {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		flex-wrap: wrap;
	}
	.subject strong {
		font-weight: 550;
	}
	.subject small,
	.person,
	.due {
		color: var(--text-2);
	}
	.due.late {
		color: var(--danger-text);
	}
	.more,
	.card-error {
		justify-content: center;
		padding: var(--space-4);
	}
	:global([data-width='xs']) .board {
		padding: var(--space-3);
	}
	:global([data-width='xs']) .labels {
		display: none;
	}
	:global([data-width='xs']) .row-button {
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-1) var(--space-2);
		padding-block: var(--space-3);
	}
	:global([data-width='xs']) .subject {
		grid-column: span 2;
	}
	:global([data-width='xs']) .person,
	:global([data-width='xs']) .due {
		font-size: var(--text-sm);
	}
</style>
