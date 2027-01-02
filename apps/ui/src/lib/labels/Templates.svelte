<script lang="ts">
	import type { LabelProfile } from '$api/LabelProfile';
	import RollPicker from './RollPicker.svelte';
	import SaveLabel from './SaveLabel.svelte';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { templateMenu } from '#lib/context-menu/work.js';
	import Cpu from '@lucide/svelte/icons/cpu';
	import CircuitBoard from '@lucide/svelte/icons/circuit-board';
	import Cable from '@lucide/svelte/icons/cable';
	import Plug from '@lucide/svelte/icons/plug';
	import Zap from '@lucide/svelte/icons/zap';
	import Waves from '@lucide/svelte/icons/waves';
	import FileInput from '@lucide/svelte/icons/file-input';
	import { onMount } from 'svelte';
	import type { LabelCatalog } from '$api/LabelCatalog';
	import type { LabelSpec } from '$api/LabelSpec';
	import type { LabelTemplate } from '$api/LabelTemplate';
	import { deleteLabelTemplate, labelTemplates } from '#lib/api/labels.js';
	import { formatFull } from '#lib/format/date.js';
	import { matchesQuery } from '#lib/format/search.js';
	import Button from '#lib/ui/Button.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Import from './Import.svelte';
	import { examples } from './forms.js';
	import { failure, versionOf } from './printers.svelte.js';
	import { rollDetails } from './rolls.js';
	let {
		catalog,
		paper,
		onpaper,
		manage,
		onopen,
		onprint,
		onrename,
		onexample,
		onnew,
		onchanged
	}: {
		catalog: LabelCatalog;
		paper: LabelProfile;
		onpaper: (p: LabelProfile, blank: boolean) => void;
		manage: boolean;
		onopen: (v: LabelTemplate) => void;
		onprint?: (v: LabelTemplate) => void;
		onrename: (before: LabelTemplate, after: LabelTemplate) => void;
		onexample: (v: LabelSpec | null) => void;
		onnew: (id: string) => void;
		onchanged: () => void;
	} = $props();
	const icons = [Cpu, Waves, Zap, Plug, CircuitBoard, Cable];
	const samples = $derived(examples(catalog.forms));
	const forms = $derived(catalog.forms.filter((f) => !['editor', 'probe'].includes(f.id)));
	let templates = $state.raw<LabelTemplate[]>([]),
		removing = $state.raw<LabelTemplate | null>(null);
	let editing = $state.raw<{ template: LabelTemplate; copy: boolean } | null>(null);
	function menu(t: LabelTemplate) {
		return {
			...templateMenu(t, manage, {
				open: () => onopen(t),
				duplicate: () => (editing = { template: t, copy: true }),
				rename: () => (editing = { template: t, copy: false }),
				print: onprint && (() => onprint?.(t)),
				remove: () => (removing = t)
			}),
			valid: () => visible.some((item) => item.id === t.id && item.version === t.version)
		};
	}
	let importing = $state(false),
		loaded = $state(false),
		query = $state(''),
		error = $state('');
	const visible = $derived(
		templates.filter((t) =>
			matchesQuery(t.name + ' ' + t.profile.name + ' ' + rollDetails(t.profile), query)
		)
	);
	async function refresh() {
		error = '';
		try {
			templates = await labelTemplates();
			loaded = true;
		} catch (e) {
			error = failure(e);
		}
	}
	onMount(() => {
		void refresh();
	});
	async function remove(t: LabelTemplate) {
		try {
			await deleteLabelTemplate(versionOf(t));
			onchanged();
			await refresh();
		} catch (e) {
			error = failure(e);
		}
	}
</script>

<div class="lbl-flow">
	<div class="lbl-row lbl-between">
		<h2 class="lbl-fill">Мои и общие шаблоны</h2>
		<RollPicker
			initial={paper}
			onpick={(p) => onpaper(p, false)}
			onblank={(p) => onpaper(p, true)}
		/>
		{#if manage}<Button icon={FileInput} onclick={() => (importing = true)}>Из Термопринта</Button
			>{/if}
	</div>
	{#if error}<Callout tone="warning">{error}</Callout>{/if}
	{#if templates.length}
		<TextInput
			type="search"
			ariaLabel="Поиск шаблонов"
			placeholder="Название или рулон"
			bind:value={query}
		/>
		<div>
			{#each visible as t (t.id)}
				<div class="lbl-line lbl-row" use:rowMenu={() => menu(t)}>
					<div class="lbl-fill">
						<strong data-menu-column="name">{t.name}</strong> · {rollDetails(t.profile)}
						<div class="lbl-muted">
							{t.shared ? 'Общий' : 'Личный'} · версия {t.version} · {formatFull(t.updated_at)}
						</div>
					</div>
					<Button size="sm" onclick={() => onopen(t)}>Открыть</Button>
					{#if !t.shared || manage}<Button size="sm" variant="ghost" onclick={() => (removing = t)}
							>Удалить</Button
						>{/if}
				</div>
			{:else}<div class="lbl-muted">Подходящих шаблонов нет.</div>{/each}
		</div>
	{:else if loaded}<div class="lbl-muted">
			Сохраните свою этикетку в быстрой печати или редакторе. Шаблон появится здесь.
		</div>{/if}
	<h2>Образцы мастерской</h2>
	<div class="lbl-muted">
		Открываются как копии с примерными данными. Остатки на складе не меняются.
	</div>
	<div class="samples">
		{#each samples as item, i (item.title)}
			{@const Icon = icons[i]!}
			<button type="button" onclick={() => onexample(item.spec)}
				><Icon size={20} /><span><strong>{item.title}</strong><small>{item.detail}</small></span
				></button
			>
		{/each}
	</div>
	<h2>Формы</h2>
	<div class="lbl-row">
		{#each forms as form (form.id)}
			<Button size="sm" onclick={() => onnew(form.id)}>{form.name}</Button>
		{/each}
	</div>
</div>
{#if editing}
	{@const template = editing.template}
	<SaveLabel
		spec={template.spec}
		profile={template.profile}
		original={editing.copy ? null : template}
		{manage}
		onclose={() => (editing = null)}
		onsave={(saved) => {
			if (saved.id === template.id) onrename(template, saved);
			editing = null;
			onchanged();
			void refresh();
		}}
		onopen={(t) => {
			editing = null;
			onopen(t);
		}}
	/>
{/if}
{#if importing}
	<Import
		{catalog}
		onclose={() => {
			importing = false;
			void refresh();
			onchanged();
		}}
	/>
{/if}
{#if removing}
	{@const t = removing}
	<ConfirmDialog
		bind:open={
			() => !!removing,
			(v) => {
				if (!v) removing = null;
			}
		}
		title={'Удалить «' + t.name + '»?'}
		confirmLabel="Удалить"
		description={t.shared
			? 'Общий шаблон исчезнет у всех сотрудников.'
			: 'Шаблон исчезнет из вашей библиотеки.'}
		onconfirm={() => remove(t)}
	/>
{/if}

<style>
	h2:not(:first-child) {
		margin-top: var(--space-3);
	}
	.samples {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(17rem, 100%), 1fr));
		gap: var(--space-2);
	}
	.samples button {
		display: flex;
		text-align: left;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-3);
		color: var(--accent-text);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
		cursor: pointer;
	}
	.samples button:hover {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.samples span {
		display: grid;
		gap: var(--space-1);
		color: var(--text);
	}
	small {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
</style>
