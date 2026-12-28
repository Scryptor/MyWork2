<script lang="ts">
	import { untrack } from 'svelte';
	import type { BlockPrint } from '$api/BlockPrint';
	import type { Margins } from '$api/Margins';
	import { ru } from '#lib/i18n/ru.js';
	import type { TemplateEditor } from './editor.svelte.js';
	import { blockAt, replaceBlock } from './ops.js';
	import NumberField from './props/NumberField.svelte';
	import { columnArea, copySize } from './sheet-bounds.js';
	import type { SheetDraft } from './sheet-draft.svelte.js';
	import { withPrint } from './sheet-move.js';

	let { editor, draft }: { editor: TemplateEditor; draft: SheetDraft } = $props();
	const t = ru.templates;
	const sides: (keyof Margins)[] = ['top', 'right', 'bottom', 'left'];
	const offsets = { before_mm: t.sheetBefore, left_mm: t.left, right_mm: t.right } as const;
	const keys = Object.keys(offsets) as (keyof typeof offsets)[];
	let reset = $state(0);
	const model = $derived(draft.template);
	const disabled = $derived(draft.starting && !draft.active);
	const target = $derived(draft.path ?? editor.selected);
	const path = $derived(target === 'page' ? null : target);
	const block = $derived(path && blockAt(model, path));
	const column = $derived(path && columnArea(model, path));
	const area = $derived(copySize(model));
	const picture = $derived(block?.print?.picture);
	const name = $derived(
		block?.body.type === 'fields' ? t.sheetTable : block && t.blockTypes[block.body.type]
	);

	// Сбросить и неверный текст, который ещё не попадал в модель.
	$effect.pre(() => {
		if (!draft.active && !draft.starting) {
			reset = untrack(() => draft.revision);
		}
	});

	function begin() {
		if (draft.active || draft.starting) return;
		if (path) void draft.beginMargins(path);
		else void draft.beginPage();
	}
	function margin(side: keyof Margins, value: number | null) {
		if (value === null) return;
		const page = model.page;
		draft.stage({ ...model, page: { ...page, margins_mm: { ...page.margins_mm, [side]: value } } });
	}
	function coordinate(axis: 'x_mm' | 'y_mm', value: number | null) {
		if (!path || !block?.print || !picture || value === null) return;
		draft.stage(
			replaceBlock(model, path, {
				...block,
				print: { ...block.print, picture: { ...picture, [axis]: value } }
			})
		);
	}
	function offset(key: keyof typeof offsets, value: number | null) {
		if (!path || !block || picture || value === null) return;
		const origin = draft.originBlock ?? blockAt(editor.template, path) ?? block;
		const print: BlockPrint = { ...(block.print ?? { band: false, keep_next: false }) };
		if (value === 0 && origin.print?.[key] === undefined) delete print[key];
		else print[key] = value;
		draft.stage(replaceBlock(model, path, withPrint(block, print, origin)));
	}
</script>

<section aria-label={t.sheetMargins}>
	{#key reset}
		<fieldset {disabled}>
			<legend>{t.sheetPageMargins}</legend>
			<div class="numbers">
				{#each sides as side (side)}
					<NumberField
						onstart={begin}
						size="sm"
						label={t[side]}
						value={model.page.margins_mm[side]}
						min={0}
						max={50}
						onchange={(v) => margin(side, v)}
					/>
				{/each}
			</div>
		</fieldset>
		{#if block && path && name && block.body.type !== 'typst_code'}
			<fieldset {disabled} class:picture={!!picture}>
				<legend>{t.sheetBlockMargins(name, column ? path[1]! + 1 : undefined)}</legend>
				{#if picture}
					<div class="numbers coordinates">
						<NumberField
							onstart={begin}
							size="sm"
							label={t.sheetX}
							value={picture.x_mm}
							min={0}
							max={area.width}
							onchange={(v) => coordinate('x_mm', v)}
						/>
						<NumberField
							onstart={begin}
							size="sm"
							label={t.sheetY}
							value={picture.y_mm}
							min={0}
							max={area.height}
							onchange={(v) => coordinate('y_mm', v)}
						/>
					</div>
				{:else}
					<div class="numbers flow">
						{#each keys as key (key)}
							<NumberField
								onstart={begin}
								size="sm"
								label={offsets[key]}
								value={block.print?.[key] ?? 0}
								min={0}
								max={key === 'before_mm' ? area.height : (column?.width ?? area.width)}
								onchange={(v) => offset(key, v)}
							/>
						{/each}
					</div>
				{/if}
			</fieldset>
		{/if}
	{/key}
</section>

<style>
	section {
		display: flex;
		align-items: flex-start;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
	}
	fieldset {
		flex: 0 1 21rem;
		min-width: 0;
		padding: 0;
		margin: 0;
		border: 0;
	}
	legend {
		padding: 0;
		margin-bottom: var(--space-1);
		color: var(--accent-text);
		font-size: var(--text-sm);
		font-weight: 600;
	}
	.picture {
		flex-basis: 23rem;
	}
	.numbers {
		display: grid;
		gap: var(--space-2);
		grid-template-columns: repeat(4, minmax(0, 1fr));
	}
	.coordinates {
		grid-template-columns: minmax(0, 1.5fr) minmax(0, 1fr);
	}
	.flow {
		grid-template-columns: minmax(0, 1.5fr) repeat(2, minmax(0, 1fr));
	}
	:global([data-width='xs']) .numbers {
		gap: var(--space-1);
	}
</style>
