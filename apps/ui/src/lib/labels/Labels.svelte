<script lang="ts">
	import { onMount, onDestroy, tick, untrack } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import Save from '@lucide/svelte/icons/save';
	import type { LabelCatalog } from '$api/LabelCatalog';
	import type { LabelRequest } from '$api/LabelRequest';
	import type { LabelTemplate } from '$api/LabelTemplate';
	import type { LabelProfile } from '$api/LabelProfile';
	import type { LabelSpec } from '$api/LabelSpec';
	import { labelCatalog, labelRolls, labelExample } from '#lib/api/labels.js';
	import { app } from '#lib/app/context.svelte.js';
	import { trackQueue } from '#lib/app/session-reset.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import ThermalDialog from './ThermalDialog.svelte';
	import { blank, type Layout } from './editor.js';
	import { LabelDocument } from './document.svelte.js';
	import { draft, issueFor, paperSize, editorSpec } from './forms.js';
	import { Station, failure } from './printers.svelte.js';
	import { Images } from './images.js';
	import QuickPrint from './QuickPrint.svelte';
	import Editor from './Editor.svelte';
	import Templates from './Templates.svelte';
	import History from './History.svelte';
	import Printers from './Printers.svelte';
	import SaveLabel from './SaveLabel.svelte';
	import Stage from './Stage.svelte';
	import Destination from './Destination.svelte';
	import './labels.css';
	let { canPrint, manage }: { canPrint: boolean; manage: boolean } = $props();
	const same = sessionGuard();
	const images = new Images();
	const doc = new LabelDocument(blank(58, 40));
	const drafts = new SvelteMap<
		string,
		{ spec: LabelSpec; original: LabelTemplate | null; dirty: boolean }
	>();
	let tab = $state(untrack(() => (canPrint ? 'quick' : 'templates')));
	let catalog = $state.raw<LabelCatalog>();
	let station = $state.raw<Station>();
	let rolls = $state.raw<LabelProfile[]>([]);
	const profiles = $derived([...(catalog?.profiles ?? []), ...rolls]);
	let error = $state(''),
		loading = $state(false),
		invalid = $state(false);
	let saving = $state(false),
		replace = $state(''),
		leaving = $state(false),
		initialized = $state(false);
	let replacing: (() => void) | undefined;
	let resolveLeave: ((ok: boolean) => void) | undefined;
	let original = $state.raw<LabelTemplate | null>(null);
	let quick = $state.raw<LabelSpec>();
	let quickOriginal = $state.raw<LabelTemplate | null>(null);
	let quickDirty = $state(false);
	let repeat = $state.raw<LabelRequest | null>(null);
	let revision = $state(0);
	let live = true;
	const spec = $derived(tab === 'editor' ? doc.spec : quick);
	const editing = $derived(tab === 'editor' ? original : quickOriginal);
	function changedPaper(t: LabelTemplate | null) {
		return !!t && !!station?.paperChanged(t.spec.template, t.profile);
	}
	const editorChanged = $derived(doc.dirty || changedPaper(original));
	const quickChanged = $derived(quickDirty || changedPaper(quickOriginal));
	const dirty = $derived(tab === 'editor' ? editorChanged : quickChanged);
	const items = $derived([
		{ value: 'quick', label: canPrint ? 'Быстрая печать' : 'Формы' },
		{ value: 'editor', label: 'Редактор' },
		{ value: 'templates', label: 'Шаблоны' },
		...(canPrint ? [{ value: 'history', label: 'История' }] : []),
		{ value: 'printers', label: 'Принтеры' }
	]);
	const pending = () =>
		editorChanged ||
		quickChanged ||
		[...drafts.values()].some((d) => d.dirty || changedPaper(d.original));
	const current = () => live && same();
	function leave() {
		if (!pending()) return Promise.resolve(true);
		if (leaving) return Promise.resolve(false);
		leaving = true;
		return new Promise<boolean>((resolve) => {
			resolveLeave = resolve;
		});
	}
	function finishLeave(ok: boolean) {
		if (ok) {
			doc.saved();
			quickDirty = false;
			original = quickOriginal = null;
			drafts.clear();
		}
		leaving = false;
		resolveLeave?.(ok);
		resolveLeave = undefined;
	}
	leaveGuard({ editor: () => doc, unsaved: pending, saved: leave });
	const forget = trackQueue({
		beforeSessionEnd: leave,
		unsaved: () => false,
		flush: async () => true,
		discard: () => finishLeave(false)
	});
	function protect(question: string, op: () => void) {
		replace = question;
		replacing = op;
	}
	async function reloadRolls() {
		try {
			const result = await labelRolls();
			if (current()) rolls = result.map((r) => r.profile);
		} catch (e) {
			if (current()) error = failure(e);
		}
	}
	async function load() {
		if (!current() || loading) return;
		loading = true;
		error = '';
		try {
			const data = await labelCatalog();
			if (!current()) return;
			const workplace = new Station(
				data,
				'mw.labels.printer.' + app.labelScope + '.' + (app.me.user_id ?? 0)
			);
			station = workplace;
			await Promise.all([workplace.refresh(), reloadRolls()]);
			if (!current()) return;
			const size = paperSize(workplace.paper);
			doc.reset(blank(size.width, size.height));
			quick = draft(data.forms, 'text');
			workplace.watch();
			catalog = data;
		} catch (e) {
			if (current()) error = failure(e);
			void app.refreshLabels();
		} finally {
			loading = false;
		}
	}
	onMount(() => {
		void load();
	});
	onDestroy(() => {
		live = false;
		resolveLeave?.(false);
		forget();
		images.dispose();
		station?.dispose();
	});
	let sampleRevision = 0;
	async function chip() {
		if (!station || !catalog || !current()) return;
		const request = ++sampleRevision;
		const before = doc.value;
		const valid = () => current() && request === sampleRevision && doc.value === before;
		const size = paperSize(station.paper, before.height > before.width);
		const { width, height, layers } = catalog.example;
		try {
			const ex =
				width === size.width && height === size.height && Array.isArray(layers)
					? editorSpec({ width, height, layers })
					: await labelExample({ width_mm: size.width, height_mm: size.height });
			if (valid()) openSpec(ex, null);
		} catch (e) {
			if (valid()) error = failure(e);
		}
	}
	function selectTab(next: string) {
		sampleRevision++;
		tab = next;
		if (next === 'quick' && quick) station?.recallPaper(quick.template);
		if (next === 'editor') {
			station?.recallPaper('editor');
			if (!initialized && !doc.dirty) void chip();
		}
	}
	function cacheQuick() {
		if (quick)
			drafts.set(quick.template, { spec: quick, original: quickOriginal, dirty: quickDirty });
	}
	function chooseForm(id: string) {
		if (id === quick?.template || !catalog) return;
		cacheQuick();
		const saved = drafts.get(id);
		drafts.delete(id);
		quick = saved?.spec ?? draft(catalog.forms, id);
		quickOriginal = saved?.original ?? null;
		if (saved) station?.recallPaper(id);
		quickDirty = saved?.dirty ?? false;
		invalid = false;
		revision++;
	}
	function openSpec(s: LabelSpec, from: LabelTemplate | null, paper?: LabelProfile) {
		if (!catalog || !station) return;
		error = '';
		saving = false;
		sampleRevision++;
		if (paper) station.usePaper(paper);
		station.rememberPaper(s.template);
		if (s.template === 'editor') {
			doc.reset(s.values.layout as Layout);
			original = from;
			initialized = true;
			tab = 'editor';
		} else {
			if (s.template !== quick?.template) cacheQuick();
			drafts.delete(s.template);
			quick = draft(catalog.forms, s.template, s.values);
			quickDirty = false;
			quickOriginal = from;
			tab = 'quick';
			invalid = false;
		}
		revision++;
	}
	let container: HTMLDivElement;
	function pick(s: LabelSpec | null, from: LabelTemplate | null = null, focusPrint = false) {
		const editor = !s || s.template === 'editor';
		const op = () => {
			if (!s) return void chip();
			openSpec(s, from, from?.profile);
			if (focusPrint)
				void tick().then(() => {
					const area = container?.querySelector<HTMLElement>('[data-label-print]');
					(area?.querySelector<HTMLElement>('input:not(:disabled)') ?? area)?.focus();
				});
		};
		const cached = s ? drafts.get(s.template) : undefined;
		if (
			(editor && (doc.value.layers.length || editorChanged)) ||
			(!editor &&
				(quick?.template === s?.template
					? quickChanged
					: cached && (cached.dirty || changedPaper(cached.original))))
		)
			protect('Открыть другой макет? Текущие изменения этой формы будут потеряны.', op);
		else op();
	}
	function empty() {
		const op = () => {
			sampleRevision++;
			station?.rememberPaper('editor');
			doc.reset(blank(doc.value.width, doc.value.height));
			original = null;
			initialized = true;
			revision++;
		};
		if (doc.value.layers.length)
			protect('Очистить этикетку? Все её слои будут удалены из редактора.', op);
		else op();
	}
	function chooseSize(p: LabelProfile, startBlank: boolean) {
		const use = () => {
			if (!station || !current()) return;
			station.previewRoll(p);
			if (startBlank) {
				openSpec(editorSpec(blank(p.width_mm, p.height_mm)), null, p);
			} else {
				tab = 'quick';
				resize(p);
			}
		};
		if (startBlank && (doc.value.layers.length || editorChanged)) {
			protect('Открыть пустой макет? Текущие слои редактора будут удалены.', use);
		} else use();
	}
	function resize(p: LabelProfile) {
		sampleRevision++;
		if (tab === 'editor') {
			station?.rememberPaper('editor');
			doc.resize(p);
			initialized = true;
		} else if (quick) {
			station?.rememberPaper(quick.template);
		}
	}
	function renamed(before: LabelTemplate, after: LabelTemplate) {
		// Только тот же самый исходник. Если редактор был открыт ещё до
		// чужой правки, он по-прежнему должен получить конфликт при сохранении.
		const matches = (source: LabelTemplate | null) =>
			source?.id === before.id && source.version === before.version;
		if (matches(original)) original = after;
		if (matches(quickOriginal)) quickOriginal = after;
		const key = before.spec.template;
		const cached = drafts.get(key);
		if (cached && matches(cached.original)) drafts.set(key, { ...cached, original: after });
	}
	function saved(v: LabelTemplate) {
		station?.rememberPaper(v.spec.template);
		if (tab === 'editor') {
			original = v;
			doc.saved();
		} else {
			quickOriginal = v;
			quickDirty = false;
		}
		saving = false;
		images.keep(v.spec);
		toast.show({ message: 'Шаблон «' + v.name + '» сохранён', tone: 'success' });
	}
	function openRepeat(r: LabelRequest) {
		repeat = r;
	}
</script>

<div class="mw-labels" bind:this={container}>
	<div class="lbl-flow">
		{#if error}<Callout tone="danger">{error}</Callout>{/if}
		{#if loading}<div role="status">Загружаем формы…</div>
		{:else if catalog && station && quick && spec}
			{@const data = catalog}
			{@const workplace = station}
			<div class="mast">
				<h1>Этикетки</h1>
				{#if tab === 'quick' || tab === 'editor'}
					<div class="pick lbl-flow">
						<Destination
							station={workplace}
							{profiles}
							onchange={resize}
							onsetup={() => (tab = 'printers')}
						/>
					</div>
				{/if}
			</div>
			<Tabs {items} bind:value={() => tab, selectTab}>
				{#snippet content(pane)}
					{#if tab === pane}
						<div class="lbl-panel">
							{#if pane === 'quick' || pane === 'editor'}
								{#if editing}
									<div class="workname">
										<strong>{editing.name}</strong> · {editing.shared ? 'Общий' : 'Личный'} · версия {editing.version}{dirty
											? ' · Изменён'
											: ''}
									</div>
								{/if}
								{#snippet saveAction()}
									{#if spec && spec.template !== 'probe'}
										<Button
											size="sm"
											icon={Save}
											disabled={!!issueFor(spec) ||
												(tab === 'quick' ? invalid : doc.invalidFields.size > 0)}
											onclick={() => (saving = true)}>Сохранить шаблон</Button
										>
									{/if}
								{/snippet}
								{#key revision}
									{#if pane === 'quick' && quick}
										<div class="lbl-spread">
											<QuickPrint
												system={workplace.selected?.system}
												catalog={data}
												spec={quick}
												{images}
												{manage}
												onform={chooseForm}
												onchange={(s) => {
													quick = s;
													workplace.rememberPaper(s.template);
													quickDirty = true;
												}}
												bind:invalid
											/>
											<Stage
												station={workplace}
												issue={issueFor(quick)}
												disabled={invalid}
												source={{ kind: 'form', spec: quick }}
												allowPrint={quick.template === 'probe' ? manage : canPrint}
												actions={saveAction}
												onsent={() => {
													if (quick) {
														images.keep(quick);
														quickDirty = false;
													}
												}}
											/>
										</div>
									{:else}
										<Editor
											{doc}
											{images}
											catalog={data}
											station={workplace}
											allowPrint={canPrint}
											actions={saveAction}
											onprinted={() => images.keep(doc.spec)}
											onexample={() => pick(null)}
											onblank={empty}
										/>
									{/if}
								{/key}
							{:else if pane === 'templates'}
								<Templates
									catalog={data}
									paper={workplace.paper}
									onpaper={chooseSize}
									{manage}
									onopen={(t) => pick(t.spec, t)}
									onprint={canPrint ? (t) => pick(t.spec, t, true) : undefined}
									onrename={renamed}
									onexample={(s) => pick(s)}
									onnew={(id) => pick(draft(data.forms, id))}
									onchanged={() => void reloadRolls()}
								/>
							{:else if pane === 'history'}
								<History station={workplace} onrepeat={openRepeat} />
							{:else if pane === 'printers'}
								<Printers
									catalog={data}
									station={workplace}
									{manage}
									onchanged={() => void reloadRolls()}
									onprobe={(p) => {
										chooseForm('probe');
										workplace.choose(p.id);
										workplace.rememberPaper('probe');
										tab = 'quick';
									}}
								/>
							{/if}
						</div>
					{/if}
				{/snippet}
			</Tabs>
			{#if saving}
				<SaveLabel
					{spec}
					profile={workplace.paper}
					original={editing}
					{manage}
					onclose={() => (saving = false)}
					onsave={saved}
					onopen={(t) => {
						saving = false;
						pick(t.spec, t);
					}}
				/>
			{/if}
			{#if repeat}
				<ThermalDialog
					job={{ source: repeat.source, plan: null }}
					{repeat}
					onclose={() => (repeat = null)}
				/>
			{/if}
		{:else}<Button onclick={() => void load()}>Загрузить снова</Button>{/if}
	</div>
</div>
<ConfirmDialog
	bind:open={
		() => !!replace,
		(v) => {
			if (!v) replace = '';
		}
	}
	title="Заменить этикетку?"
	description={replace}
	confirmLabel="Заменить"
	onconfirm={() => replacing?.()}
/>
<ConfirmDialog
	bind:open={
		() => leaving,
		(v) => {
			if (!v) finishLeave(false);
		}
	}
	title="Уйти без сохранения?"
	description="В этикетках остались изменения. Сохраните нужные макеты как шаблоны перед выходом."
	confirmLabel="Уйти без сохранения"
	onconfirm={() => finishLeave(true)}
/>

<style>
	.mast {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.pick {
		flex: 1 1 26rem;
		max-width: 42rem;
	}
	h1 {
		margin: 0;
		font-size: var(--text-2xl);
		font-weight: 600;
		letter-spacing: -0.02em;
	}
	.workname {
		margin-bottom: var(--space-3);
		color: var(--text-2);
	}
</style>
