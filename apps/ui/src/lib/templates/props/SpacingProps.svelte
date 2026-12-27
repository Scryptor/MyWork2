<script lang="ts">
	import type { Block } from '$api/Block';
	import type { Template } from '$api/Template';
	import type { BlockPrint } from '$api/BlockPrint';
	import { ru } from '#lib/i18n/ru.js';
	import type { TemplateEditor } from '../editor.svelte.js';
	import { blockAt, replaceBlock, type BlockPath } from '../ops.js';
	import { copySize, withPrint } from '../sheet-move.js';
	import NumberField from './NumberField.svelte';
	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();
	const block = $derived(blockAt(editor.template, path));
	const t = ru.templates;
	const area = $derived(copySize(editor.template));
	const size = $derived(
		(block?.body.type === 'text' && block.body.size_pt) || editor.template.font_size_pt
	);
	// Typst хранит добавочный интервал как долю кегля. Пользователь
	// видит размер в пунктах, а смена кегля сохраняет эту долю.
	const em = $derived(block?.print?.leading_em);
	const leading = $derived(em === undefined ? null : Math.round(em * size * 1000) / 1000);
	type Key = 'before_mm' | 'gap_mm' | 'cell_y_mm' | 'leading_em';
	// В обычных свойствах нет отдельного черновика. Для непрерывного
	// изменения интервалов запоминаем, был ли print у блока до набора.
	let last: { model: Template; origin: Block } | null = null;
	function set(key: Key, value: number | null) {
		if (!block) return;
		const origin =
			editor.sheet?.originBlock ?? (last?.model === editor.template ? last.origin : block);
		const print: BlockPrint = { ...(block.print ?? { band: false, keep_next: false }) };
		if (value === null) delete print[key];
		else print[key] = value;
		editor.edit(
			replaceBlock(editor.template, path, withPrint(block, print, origin)),
			path.join('.') + '.' + key
		);
		last = { model: editor.template, origin };
	}
</script>

{#if block}
	<NumberField
		label={t.beforeBlock}
		value={block.print?.before_mm ?? null}
		min={0}
		max={area.height}
		nullable
		onchange={(v) => set('before_mm', v)}
	/>
	{#if block.body.type === 'fields'}
		<NumberField
			label={t.cellInset}
			value={block.print?.cell_y_mm ?? null}
			min={0}
			max={area.height / 2}
			nullable
			onchange={(v) => set('cell_y_mm', v)}
		/>
	{/if}
	<NumberField
		label={t.paragraphGap}
		value={block.print?.gap_mm ?? null}
		min={0}
		max={area.height}
		nullable
		onchange={(v) => set('gap_mm', v)}
	/>
	<NumberField
		label={t.leading}
		value={leading}
		min={0}
		max={Math.floor(((area.height * 72) / 25.4) * 100) / 100}
		nullable
		onchange={(v) => set('leading_em', v === null ? null : Math.round((v / size) * 1e6) / 1e6)}
	/>
{/if}
