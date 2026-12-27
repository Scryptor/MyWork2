<!-- The properties of the columns: how many (2–4) and the gap between them. Fewer columns drop the last ones with their blocks, as one edit that can be undone. -->
<script lang="ts">
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import NumberField from './NumberField.svelte';
	import { ru } from '#lib/i18n/ru.js';
	import type { TemplateEditor } from '../editor.svelte.js';
	import type { BlockPath } from '../ops.js';
	import { blockProps } from './block-props.svelte.js';

	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();

	const t = ru.templates;
	const p = blockProps(
		() => editor,
		() => path,
		'columns'
	);
	const body = $derived(p.body);
	const { set } = p;

	const COUNTS = [2, 3, 4];
	const counts = COUNTS.map((n) => ({ value: n, label: String(n) }));

	function resize(n: number) {
		if (!body || p.block?.print?.band || n === body.columns.length) return;
		const columns = body.columns.slice(0, n);
		while (columns.length < n) columns.push([]);
		set({ columns });
	}
</script>

{#if body}
	<div class="props">
		{#if p.block?.print?.band}
			<p class="hint">{t.sheetBand}</p>
		{:else}
			<div class="field">
				<span class="label">{t.columnCount}</span>
				<SegmentedControl
					label={t.columnCount}
					options={counts}
					bind:value={() => body.columns.length, resize}
				/>
				<p class="hint">{t.columnsShrinkHint}</p>
			</div>
		{/if}
		<NumberField
			label={t.columnGap}
			value={body.gap_mm}
			min={0}
			max={30}
			onchange={(n) => n !== null && set({ gap_mm: n }, 'gap_mm')}
		/>
	</div>
{/if}

<style>
	.props {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1-5);
	}
	.label {
		font-size: var(--text-sm);
		font-weight: 500;
	}
	.hint {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
</style>
