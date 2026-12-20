<script lang="ts">
	import { tick, untrack } from 'svelte';
	import Copy from '@lucide/svelte/icons/copy';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import Plus from '@lucide/svelte/icons/plus';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import X from '@lucide/svelte/icons/x';
	import type { ChecklistTemplate } from '$api/ChecklistTemplate';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import type { ChecklistOutline } from '$api/ChecklistOutline';
	import type { ChecklistDevice } from '$api/ChecklistDevice';
	import { orderValues } from '#lib/api/orders.js';
	import { dictionaryUsage, listDictionary } from '#lib/api/catalogs.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { normalizeSearch } from '#lib/format/search.js';
	import { ru } from '#lib/i18n/ru.js';
	import { mergeSuggestions, newDraftKey } from '#lib/intake/draft.js';
	import { loadDictionaries } from '#lib/intake/ranking.js';
	import { sameValue } from '#lib/orders/merge.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import SortableList from '#lib/ui/SortableList.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { assignedDevices, bindings, modelDevice, sameDevice } from './suggestions.js';
	import CheckCatalog from './CheckCatalog.svelte';
	import { builtins, insertionIndex, type CatalogFilter } from './catalog.js';
	import CheckIcon from './CheckIcon.svelte';
	import CheckItemDialog from './CheckItemDialog.svelte';
	import PortPositions from './PortPositions.svelte';
	import { isPort, itemLimit as limit, outlineFor, portCopyLabel } from './positions.js';

	let {
		template,
		oncancel,
		onsave,
		busy,
		settings = false,
		local = false,
		deviceType,
		saveLabel
	}: {
		template: ChecklistTemplate;
		oncancel: () => void;
		onsave: (value: ChecklistTemplate) => void;
		busy: boolean;
		settings?: boolean;
		local?: boolean;
		deviceType?: string;
		saveLabel?: string;
	} = $props();

	let nextId = 0;
	// Числовой номер для SortableList живёт только здесь. Ключ проверки сохраняется при перестановке.
	const rowFor = (item: ChecklistItem) => ({ id: nextId++, item });
	let rows = $state.raw(untrack(() => template.items.map(rowFor)));
	let name = $state(untrack(() => template.name));
	let outline = $state(untrack(() => template.outline));
	let linked = $state(untrack(() => !!template.device));
	const emptyDevice = () => ({ device_type: '', brand: '', model: '' });
	let devices = $state<ChecklistDevice[]>(
		untrack(() =>
			template.device ? assignedDevices(template).map((d) => ({ ...d })) : [emptyDevice()]
		)
	);
	let active = $state(0);
	const device = $derived(devices[active]!);
	const mixedTypes = $derived(
		devices.some((d) => normalizeSearch(d.device_type) !== normalizeSearch(device.device_type))
	);
	const modelField = $props.id();
	let editing = $state.raw<{ item: ChecklistItem; after?: string } | null>(null);
	let positioning = $state.raw<ChecklistItem | null>(null);
	let restoring = $state(false);
	let pane = $state(untrack(() => (template.items.length ? 'list' : 'catalog')));
	let query = $state('');
	let filter = $state<CatalogFilter>('all');
	let list = $state<HTMLDivElement>();
	const standard = $derived(builtins.find((t) => t.id === template.id));
	const items = $derived(rows.map((row) => row.item));
	const full = $derived(items.length >= limit);
	const targets = $derived(
		!linked || (standard && !local)
			? []
			: devices
					.map((d) => modelDevice(d.device_type, d.brand, d.model))
					.filter((d) => d !== undefined)
	);
	const duplicate = $derived(
		linked && devices.some((d, index) => index !== active && sameDevice(d, device))
	);
	const valid = $derived(!linked || (targets.length === devices.length && !duplicate));
	const canSave = $derived(!busy && !!name.trim() && items.length > 0 && valid);

	async function addDevice() {
		devices.push({ ...device, model: '' });
		active = devices.length - 1;
		await tick();
		document.getElementById(modelField)?.focus();
	}

	function removeDevice(index: number) {
		devices.splice(index, 1);
		if (!devices.length) {
			linked = false;
			devices = [emptyDevice()];
		}
		if (index < active) active--;
		else active = Math.min(active, devices.length - 1);
	}

	export function hasChanges() {
		return (
			!valid ||
			name.trim() !== template.name.trim() ||
			outline !== template.outline ||
			!sameValue(items, template.items) ||
			!sameValue(targets, assignedDevices(template))
		);
	}

	let dictionaries = $state.raw<Partial<Record<keyof ChecklistDevice, string[]>>>({});
	let requested = false;
	$effect(() => {
		if (!settings || !linked || standard || requested) return;
		requested = true;
		void loadDictionaries(
			['device_type', 'brand'] as const,
			[],
			{ list: (kind) => listDictionary(kind), usage: dictionaryUsage },
			(lists) => (dictionaries = lists)
		);
	});

	function suggestions(key: keyof ChecklistDevice) {
		let history = $state.raw<string[]>([]);
		let previousBrand: string | undefined;
		const choices = $derived(
			mergeSuggestions(dictionaries[key] ?? [], history).map((value) => ({ value }))
		);
		$effect(() => {
			if (!settings || !linked || standard) return;
			const query = device[key].trim();
			const brand = key === 'model' ? device.brand.trim() || undefined : undefined;
			const controller = new AbortController();
			if (previousBrand !== brand) {
				previousBrand = brand;
				history = [];
			}
			const timer = setTimeout(() => {
				orderValues(key, query, brand, controller.signal).then(
					(values) => {
						if (!controller.signal.aborted) history = values;
					},
					() => {}
				);
			}, 200);
			return () => {
				clearTimeout(timer);
				controller.abort();
			};
		});
		return () => choices;
	}
	const fields = [
		{ key: 'device_type', label: ru.intake.deviceType, choices: suggestions('device_type') },
		{ key: 'brand', label: ru.intake.brand, choices: suggestions('brand') },
		{ key: 'model', label: ru.intake.model, choices: suggestions('model') }
	] as const;

	function save() {
		if (canSave && !editing && !restoring && !positioning)
			onsave({
				id: template.id,
				name: name.trim(),
				items,
				...(outline ? { outline } : {}),
				...bindings(targets)
			});
	}
	$effect(() => submitShortcut(save));

	function arrange(updated: ChecklistItem[], shape: ChecklistOutline) {
		rows = updated.map((item) => rows.find((row) => row.item === item) ?? rowFor(item));
		outline = shape;
		positioning = null;
	}

	function restore() {
		if (!standard) return;
		rows = standard.items.map(rowFor);
		name = standard.name;
		outline = standard.outline;
		pane = 'list';
	}

	function reorder(ids: number[]) {
		const ordered = ids.map((id) => rows.find((row) => row.id === id));
		if (ordered.length === rows.length && ordered.every((row) => row !== undefined)) rows = ordered;
	}

	function copyLabel(item: ChecklistItem) {
		const positioned = portCopyLabel(item, items);
		if (positioned) return positioned;
		const base = item.label.replace(/ (?:[2-9]|[1-9]\d+)$/, '');
		let suffix = 2;
		let label: string;
		do {
			const number = ' ' + suffix++;
			label = base.slice(0, 40 - number.length).trimEnd() + number;
		} while (items.some((entry) => normalizeSearch(entry.label) === normalizeSearch(label)));
		return label;
	}

	function copy(item: ChecklistItem) {
		editing = { item: { ...item, label: copyLabel(item), key: newDraftKey() }, after: item.key };
	}

	function create() {
		editing = {
			item: {
				key: newDraftKey(),
				group: items.at(-1)?.group ?? 'Дополнительно',
				label: '',
				icon: 'custom'
			}
		};
	}

	async function apply(item: ChecklistItem) {
		const after = editing?.after;
		const fromCatalog = !editing;
		editing = null;
		if (fromCatalog && isPort(item)) item = { ...item, key: newDraftKey() };
		if (items.some((entry) => entry.key === item.key)) {
			rows = rows.map((row) => (row.item.key === item.key ? { ...row, item } : row));
			return;
		}
		if (full) return;
		const at = insertionIndex(items, item.group, after);
		const added = rowFor(item);
		rows = [...rows.slice(0, at), added, ...rows.slice(at)];
		if (!fromCatalog) pane = 'list';
		await tick();
		list?.querySelector(`[data-row="${added.id}"]`)?.scrollIntoView({ block: 'nearest' });
	}
</script>

<div class="editor">
	<div class="top">
		<TextInput
			label="Название шаблона"
			placeholder="Например, игровые ноутбуки"
			bind:value={name}
			maxlength={48}
			disabled={busy}
		/>
		{#if standard && display.narrow}
			<IconButton
				icon={RotateCcw}
				label="Восстановить стандартный"
				onclick={() => (restoring = true)}
				disabled={busy}
			/>
		{:else if standard}
			<Button
				variant="ghost"
				size="sm"
				icon={RotateCcw}
				onclick={() => (restoring = true)}
				disabled={busy}>Восстановить стандартный</Button
			>
		{/if}
		{#if !local && !standard && (settings || template.device)}
			<div class="link-model">
				<Checkbox
					label={settings
						? 'Предлагать для модели'
						: 'Предлагать для ' + device.brand + ' ' + device.model}
					bind:checked={linked}
					disabled={busy}
				/>
			</div>
			{#if settings && linked}
				<Button
					size="sm"
					icon={Plus}
					aria-label="Добавить модель"
					onclick={addDevice}
					disabled={busy || !valid}>{display.phone ? 'Модель' : 'Добавить модель'}</Button
				>
				{#if devices.length > 1}
					<div class="models">
						{#each devices as entry, index (entry)}
							{@const model =
								(mixedTypes ? entry.device_type + ' · ' : '') +
								[entry.brand, entry.model].join(' ').trim()}
							<div class="model" class:active={active === index}>
								<button
									type="button"
									aria-pressed={active === index}
									disabled={busy || !valid}
									onclick={() => (active = index)}
								>
									{entry.model.trim() ? model : 'Новая модель'}
								</button>
								<IconButton
									size="sm"
									icon={X}
									label={'Убрать модель ' + (model || String(index + 1))}
									disabled={busy}
									onclick={() => removeDevice(index)}
								/>
							</div>
						{/each}
					</div>
				{/if}
				<div class="model-fields">
					{#each fields as field (field.key)}
						<Combobox
							id={field.key === 'model' ? modelField : undefined}
							label={field.label}
							bind:value={device[field.key]}
							items={field.choices()}
							disabled={busy}
							required
							error={Array.from(device[field.key].trim()).length > 256
								? 'До 256 символов'
								: field.key === 'model' && duplicate
									? 'Эта модель уже назначена'
									: undefined}
						/>
					{/each}
				</div>
			{/if}
		{/if}
		{#if display.narrow}
			<div class="switcher">
				<SegmentedControl
					size="sm"
					label="Состав шаблона"
					bind:value={pane}
					options={[
						{ value: 'list', label: 'Пункты · ' + items.length },
						{ value: 'catalog', label: 'Справочник' }
					]}
				/>
				<Button size="sm" onclick={create} disabled={full || busy}>Свой пункт</Button>
			</div>
		{/if}
	</div>
	<div class="panes">
		{#if !display.narrow || pane === 'list'}
			<section>
				{#if !display.narrow}<div class="heading">
						<h3>Пункты <span class="num" aria-live="polite">{items.length} / {limit}</span></h3>
						<Button icon={Plus} onclick={create} disabled={full || busy}>Свой пункт</Button>
					</div>{/if}
				{#if full}
					<div class="hint" role="status">
						Максимум {limit} пунктов. Уберите лишние, чтобы добавить другие.
					</div>
				{:else if items.length && !display.narrow}
					<div class="hint">Нажмите на название для правки. Перетащите пункт за ручку.</div>
				{/if}
				<div class="scroll" bind:this={list}>
					{#if !items.length}
						<div class="empty">
							<ListChecks size={32} aria-hidden="true" />
							<strong>Начните с первой проверки</strong>
							<span>Выберите готовую в справочнике или добавьте свой пункт.</span>
						</div>
					{:else}
						<SortableList
							items={rows}
							key={(row) => row.id}
							label={(row) => row.item.label}
							onreorder={reorder}
							disabled={busy}
						>
							{#snippet row(entry)}
								{@const item = entry.item}
								<div class="entry" data-row={entry.id}>
									<button
										type="button"
										class="edit"
										aria-label={'Изменить ' + item.label}
										onclick={() => (editing = { item })}
										disabled={busy}
									>
										<CheckIcon icon={item.icon} size={18} />
										<span><b>{item.label}</b><small>{item.group}</small></span>
									</button>
									{#if isPort(item)}
										<IconButton
											icon={MapPin}
											label={'Расположение ' + item.label}
											disabled={busy}
											onclick={() => (positioning = item)}
										/>
									{/if}
									<IconButton
										icon={Copy}
										label={'Копировать ' + item.label}
										disabled={full || busy}
										onclick={() => copy(item)}
									/>
									<IconButton
										icon={X}
										label={'Убрать ' + item.label}
										disabled={busy}
										onclick={() => (rows = rows.filter((row) => row.id !== entry.id))}
									/>
								</div>
							{/snippet}
						</SortableList>
					{/if}
				</div>
			</section>
		{/if}
		{#if !display.narrow || pane === 'catalog'}
			<section class="catalog">
				{#if !display.narrow}<div class="heading"><h3>Справочник</h3></div>{/if}
				<CheckCatalog {items} bind:query bind:filter disabled={busy || full} onadd={apply} />
			</section>
		{/if}
	</div>
	<div class="foot">
		{#if !display.narrow}<span
				>Нажмите <MapPin size={14} aria-hidden="true" />, чтобы указать количество и расположение
				разъёмов.</span
			>{/if}
		<Button onclick={oncancel} disabled={busy}>{ru.common.cancel}</Button>
		<Button variant="primary" disabled={!canSave} {busy} onclick={save}
			>{saveLabel ?? 'Сохранить шаблон'}</Button
		>
	</div>
</div>

{#if editing}
	<CheckItemDialog item={editing.item} {items} onclose={() => (editing = null)} onsave={apply} />
{/if}

{#if positioning}
	<PortPositions
		item={positioning}
		{items}
		outline={outline ?? outlineFor(template, deviceType || (linked ? device.device_type : ''))}
		onclose={() => (positioning = null)}
		onapply={arrange}
	/>
{/if}

{#if restoring}
	<ConfirmDialog
		bind:open={restoring}
		title="Восстановить стандартный шаблон?"
		description="Вернутся исходное название и набор проверок. Перед сохранением их можно будет изменить."
		confirmLabel="Восстановить"
		tone="primary"
		onconfirm={restore}
	/>
{/if}

<style>
	.editor {
		display: flex;
		flex-direction: column;
		min-width: 0;
		height: min(42rem, calc(100dvh - 8rem));
		min-height: 20rem;
	}
	.top,
	.foot,
	.heading,
	.entry {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.top,
	.foot {
		padding: var(--space-3) var(--space-4);
		flex-wrap: wrap;
	}
	.top {
		align-items: flex-end;
		border-bottom: 1px solid var(--border);
	}
	.top :global(.field) {
		flex: 1;
	}
	.link-model {
		display: flex;
		align-items: safe center;
		max-width: 50%;
		max-height: var(--space-12);
		overflow-y: auto;
		min-height: var(--control-md);
		overflow-wrap: anywhere;
	}
	.model-fields {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-2);
		flex-basis: 100%;
		min-width: 0;
	}
	.models,
	.model {
		display: flex;
		align-items: center;
	}
	.models {
		gap: var(--space-1);
		flex-wrap: wrap;
		flex-basis: 100%;
		max-height: calc(2 * var(--control-lg));
		overflow-y: auto;
	}
	.model {
		max-width: 100%;
		border-radius: var(--radius-md);
		background: var(--surface-3);
		padding-right: var(--space-1);
	}
	.model button {
		font-size: var(--text-sm);
		padding-inline: var(--space-2);
		min-height: var(--control-md);
		overflow-wrap: anywhere;
	}
	.model.active,
	.model.active button {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	:global([data-width='xs']) .top:has(.link-model) > :global(.field) {
		flex-basis: 100%;
	}
	:global([data-width='xs']) .link-model {
		flex: 1;
		min-width: 0;
		max-width: 100%;
	}
	:global([data-width='xs']) .model-fields {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	:global([data-width='xs']) .model-fields :global(.field:last-child) {
		grid-column: 1/-1;
	}
	.panes {
		flex: 1;
		display: grid;
		grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr);
		min-height: calc(3 * var(--control-lg));
	}
	section {
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		min-height: 0;
		min-width: 0;
	}
	.catalog {
		background: var(--surface-2);
		border-left: 1px solid var(--border);
	}
	.switcher {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		justify-content: space-between;
	}
	.scroll {
		overflow-y: auto;
		overscroll-behavior: contain;
		flex: 1;
		padding: var(--space-1);
		margin-inline: calc(-1 * var(--space-1));
	}
	.heading {
		justify-content: space-between;
		flex-wrap: wrap;
		min-height: var(--control-md);
	}
	h3 {
		margin: 0;
		font-size: var(--text-lg);
		font-weight: 600;
	}
	h3 span {
		color: var(--text-3);
		font-size: var(--text-md);
		font-weight: 400;
		margin-left: var(--space-1);
	}
	.entry {
		gap: var(--space-1);
	}
	button {
		display: flex;
		align-items: center;
		text-align: left;
		min-width: 0;
		gap: var(--space-2);
		border: 0;
		border-radius: var(--radius-sm);
		padding: var(--space-1);
		color: var(--text-2);
		font: inherit;
		background: transparent;
		cursor: pointer;
		min-height: var(--control-lg);
	}
	button:disabled {
		cursor: default;
	}
	button :global(svg) {
		flex: none;
	}
	button span {
		color: var(--text);
		overflow-wrap: anywhere;
	}
	button:hover:not(:disabled) {
		background: var(--surface-3);
	}
	.edit {
		flex: 1;
	}
	.edit b {
		font-weight: 500;
	}
	.edit small {
		display: block;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.empty {
		display: grid;
		align-content: center;
		justify-items: center;
		gap: var(--space-2);
		padding-inline: var(--space-5);
		color: var(--text-3);
		text-align: center;
		height: 100%;
	}
	.empty strong {
		color: var(--text);
		font-size: var(--text-lg);
		font-weight: 500;
	}
	.empty :global(svg) {
		color: var(--accent);
	}
	.foot {
		border-top: 1px solid var(--border);
		justify-content: flex-end;
	}
	.foot span {
		flex: 1;
	}
	.foot span :global(svg) {
		vertical-align: middle;
		color: var(--accent-text);
	}
	.foot span,
	.hint {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) .panes,
	:global([data-width='sm']) .panes {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .editor {
		height: calc(100dvh - var(--space-12) - var(--space-4));
		min-height: 0;
	}
	:global([data-width='xs']) .top {
		min-height: 0;
		overflow-y: auto;
		padding-inline: var(--space-3);
	}
	:global([data-width='xs']) .foot {
		flex: none;
		padding-inline: var(--space-3);
	}
	:global([data-width='xs']) .foot :global(.btn) {
		max-width: 100%;
	}
	:global([data-width='xs']) .panes:not(:has(.catalog)) {
		min-height: calc(2 * var(--control-lg) + var(--space-4));
	}
	:global([data-width='xs']) .switcher {
		flex-basis: 100%;
	}
	:global([data-width='xs']) .top,
	:global([data-width='xs']) .foot,
	:global([data-width='xs']) section,
	:global([data-width='sm']) section,
	:global([data-width='sm']) .top,
	:global([data-width='sm']) .foot {
		padding-block: var(--space-2);
	}
	:global([data-width='xs']) .catalog,
	:global([data-width='sm']) .catalog {
		border-left: 0;
	}
</style>
