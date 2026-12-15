<script lang="ts">
	import type { ChecklistDevice } from '$api/ChecklistDevice';
	import type { ChecklistTemplate } from '$api/ChecklistTemplate';
	import type { ChecklistTemplates } from '$api/ChecklistTemplates';
	import { app } from '#lib/app/context.svelte.js';
	import { loadTemplates, saveTemplates } from '#lib/api/checklists.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { newDraftKey } from '#lib/intake/draft.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { sameValue } from '#lib/orders/merge.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Camera from '@lucide/svelte/icons/camera';
	import Check from '@lucide/svelte/icons/check';
	import ClipboardList from '@lucide/svelte/icons/clipboard-list';
	import Computer from '@lucide/svelte/icons/computer';
	import Gamepad2 from '@lucide/svelte/icons/gamepad-2';
	import Headphones from '@lucide/svelte/icons/headphones';
	import Laptop from '@lucide/svelte/icons/laptop';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import Monitor from '@lucide/svelte/icons/monitor';
	import Search from '@lucide/svelte/icons/search';
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Speaker from '@lucide/svelte/icons/speaker';
	import Tablet from '@lucide/svelte/icons/tablet';
	import Watch from '@lucide/svelte/icons/watch';
	import Plus from '@lucide/svelte/icons/plus';
	import Copy from '@lucide/svelte/icons/copy';
	import Pencil from '@lucide/svelte/icons/pencil';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import Trash from '@lucide/svelte/icons/trash-2';
	import { countLabel } from '#lib/format/plural.js';
	import { matchesQuery } from '#lib/format/search.js';
	import { builtins, suggestTemplate } from './catalog.js';
	import { matchesDevice, modelTemplateName } from './suggestions.js';
	import CheckIcon from './CheckIcon.svelte';
	import BookmarkPlus from '@lucide/svelte/icons/bookmark-plus';
	import Eye from '@lucide/svelte/icons/eye';
	import TemplateEditor from './TemplateEditor.svelte';

	let {
		library,
		settings = false,
		device,
		current,
		templates,
		onchange,
		onselect,
		onclose
	}: {
		library: ChecklistTemplates;
		settings?: boolean;
		device?: ChecklistDevice;
		current?: ChecklistTemplate;
		templates: ChecklistTemplate[];
		onchange: (next: ChecklistTemplates) => void;
		onselect?: (template: ChecklistTemplate, mode?: 'local') => void;
		onclose?: () => void;
	} = $props();
	const devices = new Map<string, typeof ClipboardList>([
		['phone', Smartphone],
		['laptop', Laptop],
		['tablet', Tablet],
		['desktop', Computer],
		['console', Gamepad2],
		['display', Monitor],
		['watch', Watch],
		['headphones', Headphones],
		['speaker', Speaker],
		['camera', Camera],
		['universal', ListChecks]
	]);
	const admin = $derived(app.can('settings_manage'));
	const full = $derived(library.templates.length >= 64);
	let query = $state('');
	let editing = $state.raw<ChecklistTemplate | null>(null);
	let editor = $state<TemplateEditor>();
	let base: ChecklistTemplates;
	let copyId = $state('');
	let local = $state(false);
	let error = $state('');
	let busy = $state(false);
	let removing = $state.raw<ChecklistTemplate | null>(null);
	let discard = $state(false);
	const restore = $derived(builtins.some((t) => t.id === removing?.id));
	let preview = $state.raw<ChecklistTemplate | null>(null);
	const modelLabel = (d: ChecklistDevice) => d.brand + ' ' + d.model;
	const deviceLabel = (d: ChecklistDevice) => d.device_type + ' · ' + modelLabel(d);
	const filtered = $derived(
		templates.filter((t) =>
			matchesQuery(t.name + ' ' + (t.device ? deviceLabel(t.device) : ''), query)
		)
	);
	const matched = $derived(settings ? [] : filtered.filter((t) => matchesDevice(t, device)));
	const others = $derived(filtered.filter((t) => !matched.includes(t)));
	const copyName = (name: string) => Array.from(name).slice(0, 40).join('').trimEnd() + ' (копия)';

	function fromOrder() {
		if (!current || !admin) return;
		const name = device ? modelTemplateName(device) : current.name;
		begin({ id: newDraftKey(), name, items: current.items, ...(device ? { device } : {}) });
	}
	function choose(t: ChecklistTemplate, editable: boolean) {
		if (!settings) onselect?.(t);
		else if (editable) begin(t);
		else preview = t;
	}
	function begin(t: ChecklistTemplate, onlyHere = false) {
		error = '';
		base = library;
		copyId = '';
		local = onlyHere;
		editing = t;
	}

	function remove(t: ChecklistTemplate) {
		error = '';
		base = library;
		removing = t;
	}

	// Версия у всей библиотеки одна. При конфликте повторяем запись только
	// если выбранный шаблон в другой смене не изменился.
	async function store(id: string, next: ChecklistTemplate | null) {
		if (busy || !admin) return false;
		if (!next && !base.templates.some((t) => t.id === id)) return true;
		busy = true;
		error = '';
		const write = (source: ChecklistTemplates) => {
			const templates = [...source.templates];
			const index = templates.findIndex((t) => t.id === id);
			if (index >= 0) templates.splice(index, 1, ...(next ? [next] : []));
			else if (next) templates.push(next);
			return saveTemplates({ version: source.version, templates });
		};
		try {
			try {
				onchange(await write(base));
				return true;
			} catch (e) {
				if (!(e instanceof ApiError && e.status === 409)) throw e;
			}
			const latest = await loadTemplates();
			onchange(latest);
			const before = base.templates.find((t) => t.id === id);
			const after = latest.templates.find((t) => t.id === id);
			if (sameValue(after, next ?? undefined)) return true;
			if (!sameValue(before, after)) {
				if (next) {
					base = latest;
					copyId = newDraftKey();
					error =
						'Другой сотрудник изменил или удалил этот шаблон. Сохраните свою версию отдельной копией.';
				} else if (editing) {
					// В редакторе остался прежний состав. Повторное сохранение не должно стереть чужую правку.
					error =
						'Другой сотрудник изменил этот шаблон. Закройте редактор и проверьте новую версию перед восстановлением.';
				} else {
					error =
						'Список обновлён. Другой сотрудник изменил этот шаблон. Проверьте его перед удалением.';
				}
				return false;
			}
			base = latest;
			onchange(await write(latest));
			return true;
		} catch (e) {
			error = errorReason(e);
			return false;
		} finally {
			busy = false;
		}
	}
	async function save(t: ChecklistTemplate) {
		if (busy || discard || !editing) return;
		const value = copyId ? { ...t, id: copyId, name: copyName(t.name) } : t;
		const reset = settings && builtins.some((standard) => sameValue(standard, value));
		if (local || (await store(value.id, reset ? null : value))) {
			editing = null;
			query = '';
			if (local) onselect?.(value, 'local');
			else if (!settings) onselect?.(value);
		}
	}
	async function confirmRemoval() {
		if (removing) await store(removing.id, null);
	}
	function cancelEdit() {
		editing = null;
		copyId = '';
		error = '';
	}

	function close() {
		if (busy || discard) return;
		if (!editing) onclose?.();
		else if (editor?.hasChanges()) discard = true;
		else cancelEdit();
	}
</script>

{#snippet cards(entries: ChecklistTemplate[])}
	<div class="grid" class:single={display.narrow}>
		{#each entries as t (t.id)}
			{@const basic = builtins.some((b) => b.id === t.id)}
			{@const changed = library.templates.some((b) => b.id === t.id)}
			{@const editable = admin && (!full || changed)}
			{@const Device =
				devices.get(t.device ? suggestTemplate(t.device.device_type) : t.id) ?? ClipboardList}
			{@const selected = !settings && current?.id === t.id && sameValue(current, t)}
			<div class="template" class:selected>
				<button
					class="choose"
					aria-current={selected ? 'true' : undefined}
					type="button"
					aria-label={(settings
						? editable
							? 'Редактировать '
							: 'Посмотреть '
						: 'Применить шаблон ') + t.name}
					onclick={() => choose(t, editable)}
				>
					<span class="device"><Device size={20} aria-hidden="true" /></span>
					<span class="details">
						<strong>{t.name}</strong>
						<span
							>{countLabel(t.items.length, ['пункт', 'пункта', 'пунктов'])} · {t.device
								? deviceLabel(t.device)
								: basic
									? changed
										? 'Изменённый'
										: 'Встроенный'
									: 'Свой'}</span
						>
					</span>
					{#if selected}<Check size={16} aria-hidden="true" />
					{:else if settings && editable}<Pencil size={16} aria-hidden="true" />
					{:else if settings}<Eye size={16} aria-hidden="true" />
					{/if}
				</button>
				{#if settings && admin}
					<IconButton
						label={'Копировать ' + t.name}
						disabled={full}
						icon={Copy}
						onclick={() => begin({ id: newDraftKey(), name: copyName(t.name), items: t.items })}
					/>
					{#if changed}<IconButton
							label={(basic ? 'Восстановить ' : 'Удалить ') + t.name}
							icon={basic ? RotateCcw : Trash}
							onclick={() => remove(t)}
						/>{/if}
				{/if}
			</div>
		{/each}
	</div>
{/snippet}

{#snippet list()}
	<div class="library" class:settings>
		<div class="actions">
			<TextInput
				type="search"
				ariaLabel="Найти шаблон"
				placeholder={display.narrow ? 'Шаблон или модель' : 'Название, бренд или модель'}
				bind:value={query}
			>
				{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
				{#snippet suffix()}<span class="num" aria-live="polite"
						>{filtered.length} из {templates.length}</span
					>{/snippet}
			</TextInput>
			{#if settings}
				{#if admin}<Button
						variant="primary"
						icon={Plus}
						disabled={full}
						onclick={() => begin({ id: newDraftKey(), name: '', items: [] })}>Новый шаблон</Button
					>{/if}
			{:else if current}
				{@const sheet = current}
				<Button icon={Pencil} onclick={() => begin(sheet, true)}>Изменить только в заказе</Button>
				{#if admin}<Button icon={BookmarkPlus} variant="primary" disabled={full} onclick={fromOrder}
						>Сохранить как шаблон</Button
					>{/if}
			{/if}
		</div>
		{#if full && admin}
			<p role="status">
				Сохранено 64 шаблона. Чтобы добавить новый, удалите один из своих шаблонов или восстановите
				встроенный в настройках.
			</p>
		{:else if settings && admin}
			<p>
				Изменения будут доступны всей мастерской. В существующих заказах сохранятся исходные
				проверки.
			</p>
		{:else if !settings && admin}
			<p>
				В шаблон войдут пункты и расположение разъёмов. Отметки, комментарии и фотографии останутся
				в заказе.
			</p>
		{/if}
		{#if !filtered.length}<p>Шаблонов по этому запросу нет.</p>{/if}
		{#if matched.length && device}
			<h3>Для {modelLabel(device)}</h3>
			{@render cards(matched)}
			{#if others.length}<h3>Остальные шаблоны</h3>{/if}
		{/if}
		{@render cards(others)}
	</div>
{/snippet}

{#if settings}
	{#if error && !editing}<p class="error" role="alert">{error}</p>{/if}
	{@render list()}
{/if}
{#if !settings || editing}
	<Dialog
		bind:open={
			() => true,
			(v) => {
				if (!v) close();
			}
		}
		title={editing
			? local
				? 'Проверки в этом заказе'
				: 'Шаблон мастерской'
			: 'Шаблоны чек-листов'}
		size="xl"
		dismissible={!busy}
	>
		{#if error}<p class="error" role="alert">{error}</p>{/if}
		{#if editing}
			<TemplateEditor
				bind:this={editor}
				template={editing}
				{busy}
				{settings}
				{local}
				saveLabel={local ? 'Применить к заказу' : copyId ? 'Сохранить копию' : undefined}
				oncancel={close}
				onsave={save}
			/>
		{:else}
			{@render list()}
		{/if}
	</Dialog>
{/if}
{#if preview}
	<Dialog
		open
		title={preview.name}
		description={preview.device ? deviceLabel(preview.device) : undefined}
		onclose={() => (preview = null)}
	>
		{#each preview.items as entry, index (entry.key)}
			{#if preview.items[index - 1]?.group !== entry.group}<h3>{entry.group}</h3>{/if}
			<div class="inspection"><CheckIcon icon={entry.icon} size={18} />{entry.label}</div>
		{/each}
	</Dialog>
{/if}
<ConfirmDialog
	bind:open={
		() => !!removing,
		(v) => {
			if (!v) removing = null;
		}
	}
	title={restore ? 'Вернуть встроенный шаблон?' : 'Удалить шаблон?'}
	description={'Изменение «' +
		removing?.name +
		'» затронет всю мастерскую. В заказах сохранятся исходные проверки.'}
	confirmLabel={restore ? 'Восстановить' : 'Удалить'}
	onconfirm={confirmRemoval}
/>
{#if discard}
	<ConfirmDialog
		bind:open={discard}
		title="Закрыть редактор шаблона?"
		description="Несохранённые изменения пропадут."
		confirmLabel="Не сохранять"
		onconfirm={cancelEdit}
	/>
{/if}

<style>
	.library {
		padding: var(--space-4);
	}
	.settings {
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
	}
	h3 {
		margin: var(--space-3) 0 var(--space-2);
		font-weight: 600;
		font-size: var(--text-md);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.inspection {
		gap: var(--space-2);
		padding: var(--space-1) 0;
		overflow-wrap: anywhere;
	}
	.inspection :global(svg) {
		color: var(--text-3);
		flex: none;
	}
	.inspection,
	.actions,
	.template,
	.choose,
	.device {
		display: flex;
		align-items: center;
	}
	.actions {
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.actions :global(.field) {
		flex: 1 1 var(--sidebar-width);
	}
	:global([data-width='xs']) .actions :global(.field) {
		flex-basis: 100%;
	}
	.actions :global(.btn) {
		max-width: 100%;
	}
	:global([data-width='xs']) .actions :global(.btn) {
		flex: 1 1 auto;
	}
	.actions + .grid {
		margin-top: var(--space-3);
	}
	p,
	.num,
	.details span {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	p {
		margin: var(--space-3) 0;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-1) var(--space-4);
	}
	.grid.single {
		grid-template-columns: minmax(0, 1fr);
	}
	.template {
		border-bottom: 1px solid var(--border);
		padding-inline: var(--space-2);
		gap: var(--space-1);
	}
	.choose {
		flex: 1;
		min-width: 0;
		text-align: left;
		background: transparent;
		border: 0;
		padding: var(--space-2) 0;
		cursor: pointer;
		gap: var(--space-3);
		font: inherit;
		color: var(--text);
		overflow-wrap: anywhere;
	}
	.details {
		display: grid;
		min-width: 0;
		gap: var(--space-0-5);
		flex: 1;
	}
	.details strong {
		font-weight: 600;
	}
	.device {
		justify-content: center;
		height: var(--control-lg);
		width: var(--control-lg);
		color: var(--text-2);
		border-radius: var(--radius-md);
		background: var(--surface-3);
		flex: none;
	}
	.selected,
	.template:has(.choose:hover) {
		background: var(--surface-2);
		border-color: transparent;
		border-radius: var(--radius-md);
	}
	.selected {
		background: var(--accent-soft);
	}
	.selected .device {
		background: var(--accent);
		color: var(--on-accent);
	}
	.selected .choose,
	.selected .details span,
	.choose:hover {
		color: var(--accent-text);
	}
	.choose > :global(svg) {
		flex: none;
	}
	.settings .choose > :global(svg) {
		color: var(--text-2);
		margin-inline: var(--space-2);
	}
	.settings .choose:hover > :global(svg) {
		color: var(--accent-text);
	}
	.error {
		color: var(--danger-text);
		background: var(--danger-soft);
		padding: var(--space-2) var(--space-4);
		position: sticky;
		top: 0;
		z-index: var(--z-sticky);
		margin: 0;
	}
	:global([data-width='xs']) .library {
		padding: var(--space-3);
	}
	:global([data-width='xs']) .choose {
		gap: var(--space-2);
	}
	:global([data-width='xs']) .template {
		padding-inline: var(--space-1);
	}
</style>
