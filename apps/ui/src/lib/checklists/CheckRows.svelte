<script lang="ts">
	import { tick } from 'svelte';
	import type { Checklist } from '$api/Checklist';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import Check from '@lucide/svelte/icons/check';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import Minus from '@lucide/svelte/icons/minus';
	import Ban from '@lucide/svelte/icons/ban';
	import MessageSquarePlus from '@lucide/svelte/icons/message-square-plus';
	import Plus from '@lucide/svelte/icons/plus';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import { newDraftKey } from '#lib/intake/draft.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { display } from '#lib/design/prefs.svelte.js';
	import CheckIcon from './CheckIcon.svelte';
	import CheckCatalog from './CheckCatalog.svelte';
	import CheckItemDialog from './CheckItemDialog.svelte';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import PortMap from './PortMap.svelte';
	import { hasPosition, isPort, itemLimit, outlineFor } from './positions.js';
	import {
		previousResult,
		labels,
		mark,
		pendingByGroup,
		sectionStatus,
		statuses,
		type Status
	} from './inspection.js';
	import { hintFor, insertionIndex, isPortGroup, portGroup } from './catalog.js';
	let {
		sheet,
		deviceType,
		previous,
		readonly,
		onposition,
		onchange
	}: {
		sheet: Checklist;
		deviceType?: string;
		previous?: Checklist | null;
		readonly: boolean;
		onposition: (item: ChecklistItem) => void;
		onchange: (sheet: Checklist) => void;
	} = $props();
	const icons = { ok: Check, defect: TriangleAlert, skipped: Minus, absent: Ban };
	const short = { ok: 'Исправно', defect: 'Дефект', skipped: 'Пропуск', absent: 'Нет в модели' };
	const items = $derived(sheet.template.items);
	const firstPortIndex = $derived(items.findIndex(isPort));
	const firstPort = $derived(items[firstPortIndex]);
	const portHeader = $derived(
		items.findLastIndex((item, i) => i <= firstPortIndex && items[i - 1]?.group !== item.group)
	);
	const positioned = $derived(items.some(hasPosition));
	let expanded = $state(true);
	let selectedPort = $state('');
	let clearing = $state.raw<ChecklistItem>();
	const pending = $derived(pendingByGroup(sheet));
	const groups = $derived([...pending.keys()]);
	const full = $derived(items.length >= itemLimit);
	const compact = $derived(display.phone && display.value.layoutWidth < 320);
	const results = $derived(new Map(sheet.results.map((r) => [r.key, r])));
	let adding = $state('');
	let query = $state('');
	let custom = $state.raw<ChecklistItem>();
	let writing = $state('');
	let selected = $state('');
	let list = $state<HTMLDivElement>();
	const addLabel = (group: string) => (isPortGroup(group) ? 'Добавить разъём' : 'Добавить пункт');

	function create() {
		custom = {
			key: newDraftKey(),
			group: adding,
			label: query.trim(),
			icon: isPortGroup(adding) ? 'custom-port' : 'custom'
		};
		adding = '';
	}

	async function add(item: ChecklistItem) {
		if (readonly || full || items.some((entry) => entry.key === item.key)) return;
		adding = '';
		custom = undefined;
		const at = insertionIndex(items, item.group);
		const updated = [...items.slice(0, at), item, ...items.slice(at)];
		onchange({ ...sheet, template: { ...sheet.template, items: updated } });
		await tick();
		focusRow(item.key);
	}

	export function focusRow(key: string) {
		const row = Array.from(list?.querySelectorAll<HTMLElement>('[data-key]') ?? []).find(
			(el) => el.dataset.key === key
		);
		if (!row) return;
		selectedPort = items.some((i) => i.key === key && isPort(i)) ? key : '';
		row.focus({ preventScroll: true });
		row.scrollIntoView({ block: 'nearest' });
	}

	function choose(item: ChecklistItem, status: Status) {
		const { key, group } = item;
		selected = group;
		selectedPort = isPort(item) ? key : '';
		const old = results.get(key);
		if (old?.status === status && old.note.trim()) {
			clearing = item;
			return;
		}
		writing = '';
		onchange(mark(sheet, key, old?.status === status ? null : status));
	}
	export function jump(group: string) {
		const header = Array.from(list?.querySelectorAll<HTMLElement>('[data-heading]') ?? []).find(
			(el) => el.dataset.heading === group
		);
		if (!list || !header) return;
		list.scrollTop += header.getBoundingClientRect().top - list.getBoundingClientRect().top;
		selected = group;
	}
	function follow() {
		if (!list) return;
		const top = list.getBoundingClientRect().top;
		const bottom = top + list.clientHeight;
		let seen = groups[0] ?? '';
		if (list.scrollTop < 2) {
			selected = seen;
			return;
		}
		const coverage: Record<string, number> = Object.fromEntries(groups.map((group) => [group, 0]));
		for (const el of list.querySelectorAll<HTMLElement>('[data-section]')) {
			const rect = el.getBoundingClientRect();
			if (rect.top > bottom) break;
			if (rect.bottom <= top) continue;
			const group = el.dataset.section!;
			const visible = Math.min(bottom, rect.bottom) - Math.max(top, rect.top);
			coverage[group] = (coverage[group] ?? 0) + visible;
		}
		for (const header of list.querySelectorAll<HTMLElement>('[data-heading]')) {
			if (Math.abs(header.getBoundingClientRect().top - top) < 2) {
				selected = header.dataset.heading ?? seen;
				return;
			}
		}
		for (const group of groups) if ((coverage[group] ?? 0) > (coverage[seen] ?? 0)) seen = group;
		selected =
			list.scrollHeight - list.scrollTop - list.clientHeight < 2 ? (groups.at(-1) ?? seen) : seen;
	}
</script>

{#snippet addButton(group: string)}
	<Button
		size="sm"
		icon={Plus}
		disabled={full}
		aria-label={addLabel(group)}
		title={full ? 'В чек-листе может быть не более ' + itemLimit + ' пунктов' : undefined}
		onclick={() => {
			query = '';
			adding = group;
		}}>{compact ? (isPortGroup(group) ? 'Разъём' : 'Пункт') : addLabel(group)}</Button
	>
{/snippet}

<div class="checks" class:compact>
	{#if !display.narrow}
		<nav aria-label="Разделы проверки">
			{#each groups as group (group)}
				<button
					type="button"
					class:current={(selected || groups[0]) === group}
					aria-current={(selected || groups[0]) === group ? 'location' : undefined}
					onclick={() => jump(group)}
				>
					<span>{group}</span>
					<small>{sectionStatus(pending.get(group) ?? 0)}</small>
				</button>
			{/each}
		</nav>
	{/if}
	<div class="items" bind:this={list} onscroll={follow}>
		{#each items as item, index (item.key)}
			{@const answer = results.get(item.key)}
			{@const old = previousResult(previous, item, sheet.template.id)}
			{@const hint = hintFor(item.key) || hintFor(item.icon)}
			{#if items[index - 1]?.group !== item.group}
				<div class="heading" data-heading={item.group}>
					<div class="title">
						<h4>{item.group}</h4>
						{#if display.narrow}<small>{sectionStatus(pending.get(item.group) ?? 0)}</small>{/if}
					</div>
					{#if firstPort && index === portHeader}
						{#if positioned}
							<Button
								size="sm"
								variant="ghost"
								icon={MapPin}
								aria-expanded={expanded}
								onclick={() => (expanded = !expanded)}>Схема разъёмов</Button
							>
						{:else if !readonly}
							{#if display.narrow}
								<IconButton
									icon={MapPin}
									label="Расположение"
									onclick={() => onposition(firstPort!)}
								/>
							{:else}
								<Button
									size="sm"
									variant="ghost"
									icon={MapPin}
									onclick={() => onposition(firstPort!)}>Расположение</Button
								>
							{/if}
						{/if}
					{/if}
					{#if !readonly}{@render addButton(item.group)}{/if}
				</div>
			{/if}
			{#if item === firstPort && positioned && expanded}
				<div class="map" data-section={item.group}>
					<PortMap
						{items}
						results={sheet.results}
						outline={outlineFor(sheet.template, deviceType)}
						selected={selectedPort}
						onselect={focusRow}
					/>
				</div>
			{/if}
			<div
				class="row"
				class:highlight={positioned && selectedPort === item.key}
				data-section={item.group}
				data-key={item.key}
				tabindex="-1"
				onfocusin={() => (selectedPort = isPort(item) ? item.key : '')}
				role="group"
				aria-label={item.label}
			>
				<div class="line">
					<div class="name">
						<span class="symbol"><CheckIcon icon={item.icon} /></span>
						{#if !readonly && isPort(item)}
							<button
								type="button"
								class="location"
								aria-label={'Расположение — ' + item.label}
								title="Указать сторону и количество разъёмов"
								onclick={() => onposition(item)}
								><span>{item.label}</span><ChevronDown size={14} aria-hidden="true" /></button
							>
						{:else}<span>{item.label}</span>{/if}
						{#if hint}<HelpHint title={item.label} text={hint} />{/if}
					</div>
					<div class="picks">
						{#each statuses as status (status)}
							{@const Icon = icons[status]}
							<button
								type="button"
								class={status}
								aria-label={labels[status]}
								title={labels[status]}
								aria-pressed={answer?.status === status}
								disabled={readonly}
								onclick={() => choose(item, status)}
							>
								{#if !display.narrow}<Icon size={14} aria-hidden="true" />{/if}
								{display.narrow ? short[status] : labels[status]}
							</button>
						{/each}
						{#if !readonly}
							<IconButton
								icon={MessageSquarePlus}
								label={'Примечание — ' + item.label}
								disabled={!answer}
								pressed={writing === item.key}
								onclick={() => (writing = writing === item.key ? '' : item.key)}
							/>
						{/if}
					</div>
				</div>
				{#if old}<div class="before">
						При приёме · {labels[old.status]}{old.note ? ' · ' + old.note : ''}
					</div>{/if}
				{#if answer && (answer.status === 'defect' || answer.note || writing === item.key)}
					<div class="note">
						<TextInput
							ariaLabel={'Примечание — ' + item.label}
							value={answer.note}
							{readonly}
							maxlength={100}
							placeholder={answer.status === 'defect'
								? 'Опишите дефект и его расположение'
								: 'Примечание для клиента'}
							oninput={(text) => {
								writing = item.key;
								onchange(mark(sheet, item.key, answer.status, text));
							}}
						/>
					</div>
				{/if}
			</div>
		{/each}
		{#if !readonly && !groups.some(isPortGroup)}
			<div class="more">{@render addButton(portGroup)}</div>
		{/if}
	</div>
</div>

{#if adding}
	<Dialog open title={addLabel(adding)} onclose={() => (adding = '')}>
		<div class="catalog">
			<CheckCatalog
				{items}
				bind:query
				group={isPortGroup(adding) ? portGroup : adding}
				onadd={(item) => add(isPort(item) ? { ...item, key: newDraftKey() } : item)}
				onposition={(item) => {
					adding = '';
					onposition(item);
				}}
			/>
		</div>
		{#snippet footer()}
			<Button onclick={() => (adding = '')}>{ru.common.cancel}</Button>
			<Button icon={Plus} onclick={create}>Свой пункт</Button>
		{/snippet}
	</Dialog>
{:else if custom}
	<CheckItemDialog item={custom} {items} onclose={() => (custom = undefined)} onsave={add} />
{/if}
{#if clearing}
	{@const target = clearing}
	<ConfirmDialog
		bind:open={
			() => true,
			(value) => {
				if (!value) clearing = undefined;
			}
		}
		title="Снять отметку?"
		description={'Вместе с отметкой «' +
			target.label +
			'» удалится примечание «' +
			results.get(target.key)?.note +
			'».'}
		confirmLabel="Снять отметку"
		onconfirm={() => {
			writing = '';
			onchange(mark(sheet, target.key, null));
		}}
	/>
{/if}

<style>
	.checks {
		min-height: calc(var(--space-12) * 4);
		display: flex;
		flex: 1;
	}
	:global([data-width]:not([data-width='xs'])) .checks {
		min-height: min(25dvh, calc(var(--space-12) * 4));
	}
	nav {
		background: var(--surface-2);
		border-right: 1px solid var(--border);
		width: calc(var(--sidebar-width) - var(--space-4));
		padding: var(--space-3) var(--space-2);
		overflow: auto;
		flex: none;
	}
	nav button,
	.picks button {
		display: flex;
		align-items: center;
		font: inherit;
		color: var(--text-2);
		border: 0;
		cursor: pointer;
		background: transparent;
	}
	nav button {
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-0-5);
		text-align: left;
		width: 100%;
		border-radius: var(--radius-sm);
		padding: var(--space-2);
		margin-bottom: var(--space-1);
		overflow-wrap: anywhere;
		min-height: var(--control-lg);
	}
	nav button.current {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
	}
	nav small,
	.title small {
		color: var(--text-3);
		font-size: var(--text-sm);
		font-variant-numeric: tabular-nums;
		font-weight: 400;
		white-space: nowrap;
	}
	nav .current small {
		color: inherit;
	}
	.items {
		overflow: auto;
		min-width: 0;
		flex: 1;
		scrollbar-gutter: stable;
		padding: 0 var(--space-4) var(--space-10);
	}
	.heading {
		display: flex;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding: var(--space-4) 0 var(--space-2);
		border-bottom: 1px solid var(--border-strong);
	}
	.title {
		flex: 1 1 auto;
	}
	h4 {
		margin: 0;
		font-size: var(--text-lg);
		overflow-wrap: anywhere;
	}
	.more {
		padding-top: var(--space-3);
	}
	.catalog {
		display: flex;
		flex-direction: column;
		height: min(32rem, calc(100dvh - 13rem));
		min-height: 12rem;
		gap: var(--space-2);
	}
	:global([data-width='xs']) .catalog {
		height: 100%;
	}
	.row {
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.map {
		padding-block: var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.row.highlight {
		background: var(--accent-soft);
		box-shadow: 0 0 0 var(--space-1) var(--accent-soft);
		border-radius: var(--radius-sm);
	}
	.name,
	.line,
	.picks,
	.symbol {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.name {
		font-weight: 500;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.location {
		border: 0;
		background: transparent;
		font: inherit;
		color: var(--accent-text);
		display: inline-flex;
		text-align: left;
		align-items: center;
		gap: var(--space-1);
		cursor: pointer;
		min-width: 0;
		min-height: var(--control-md);
		padding: 0;
		overflow-wrap: anywhere;
	}
	.location:hover span {
		text-decoration: underline;
	}
	.location :global(svg) {
		flex: none;
	}
	.symbol {
		color: var(--accent-text);
		flex: none;
	}
	.line {
		justify-content: space-between;
	}
	.picks {
		gap: var(--space-1);
		flex: none;
	}
	.picks button {
		border: 1px solid var(--border);
		min-height: var(--control-md);
		font-weight: 500;
		gap: var(--space-1);
		font-size: var(--text-sm);
		justify-content: center;
		padding: 0 var(--space-1-5);
		border-radius: var(--radius-sm);
		white-space: nowrap;
	}
	.picks button:disabled {
		cursor: default;
	}
	nav button:hover,
	.picks button:hover:not(:disabled) {
		background: var(--surface-3);
		border-color: var(--border-strong);
	}
	.picks button[aria-pressed='true'] {
		background: var(--tone);
		color: var(--ink);
		border-color: currentColor;
		box-shadow: inset 0 0 0 1px var(--tone);
	}
	.ok {
		--tone: var(--success-soft);
		--ink: var(--success-text);
	}
	.defect {
		--tone: var(--danger-soft);
		--ink: var(--danger-text);
	}
	.absent {
		--tone: var(--surface-3);
		--ink: var(--text);
	}
	.skipped {
		--tone: var(--warning-soft);
		--ink: var(--warning-text);
	}
	.note,
	.before {
		margin: var(--space-2) 0 0 calc(var(--space-5) + var(--space-2));
	}
	.before {
		font-size: var(--text-sm);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	:global([data-width='xs']) .line {
		align-items: stretch;
		flex-direction: column;
	}
	:global([data-width='xs']) .items {
		padding-inline: var(--space-3);
	}
	:global([data-width='xs']) .picks button {
		flex: 1 0 min-content;
		padding: var(--space-0-5);
		white-space: normal;
		min-height: var(--control-lg);
		font-size: var(--text-sm);
		line-height: var(--leading-tight);
	}
	:global([data-width='xs']) .picks {
		flex-wrap: wrap;
		align-items: stretch;
	}

	:global([data-width='xs']) .picks :global(.ib) {
		align-self: center;
	}
	.name :global(.ib) {
		flex: none;
	}
	.name :global(.ib svg) {
		flex: none;
	}
	.name :global(.ib) {
		color: var(--text-3);
	}

	:global([data-width='xs']) .note,
	:global([data-width='xs']) .before {
		margin-left: 0;
	}
	.compact .line {
		position: relative;
	}
	.compact .name {
		padding-right: var(--control-lg);
		min-height: var(--control-md);
	}
	.compact .picks {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.compact .picks :global(.ib) {
		position: absolute;
		right: 0;
		top: 0;
	}
</style>
