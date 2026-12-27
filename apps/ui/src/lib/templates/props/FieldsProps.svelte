<!-- The properties of a «Поля» block: its rows, «Сетка», each row with its title, value, «Скрывать, если пусто» and
     «Жирная»; «Добавить строку» and «Удалить строку». The rows are dragged to a new order. -->
<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import { untrack } from 'svelte';
	import type { BlockBody } from '$api/BlockBody';
	import type { FieldRow } from '$api/FieldRow';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import SortableList from '#lib/ui/SortableList.svelte';
	import type { TemplateEditor } from '../editor.svelte.js';
	import { blockAt, replaceBlock, type BlockPath } from '../ops.js';
	import FieldRowProps from './FieldRowProps.svelte';

	type Body = Extract<BlockBody, { type: 'fields' }>;
	/** What the template allows: `MAX_ROWS` of `crates/mw-domain/src/document_template.rs`. */
	const MAX_ROWS = 50;

	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();

	const t = ru.templates;
	const block = $derived(blockAt(editor.template, path));
	const body = $derived(block?.body.type === 'fields' ? block.body : null);
	const key = $derived(path.join('.'));
	const full = $derived((body?.rows.length ?? 0) >= MAX_ROWS);

	// The rows keep their keys while they are added, removed and moved here; a list changed otherwise
	// (an undo) gets new ones. The keys are state set by an explicit update, not by a `$derived`.
	let ids = $state.raw<number[]>([]);
	let nextId = 0;
	let previousRow: number | null = null;
	let previousRows: FieldRow[] | undefined;
	const fresh = (n: number) => Array.from({ length: n }, () => nextId++);
	$effect.pre(() => {
		const n = body?.rows.length ?? 0;
		const selected = editor.selectedPart?.row ?? null;
		if (untrack(() => ids.length) !== n) ids = fresh(n);
		else if (
			previousRows !== body?.rows &&
			previousRow !== null &&
			selected !== null &&
			previousRow !== selected
		) {
			// Перестановка с листа сохраняет ключ перемещённой строки, даже
			// если две строки имеют одинаковые названия и подстановки.
			const order = untrack(() => [...ids]);
			order.splice(selected, 0, order.splice(previousRow, 1)[0]!);
			ids = order;
		}
		previousRow = selected;
		previousRows = body?.rows;
	});
	const rows = $derived((body?.rows ?? []).map((row, i) => ({ row, i, id: ids[i] ?? -1 - i })));

	function setRows(next: FieldRow[], field?: string, from?: number[]) {
		if (!block || !body) return;
		let part = editor.selectedPart;
		if (from && part && part.row !== null) {
			// from[newIndex] — индекс исходной строки до перемещения или удаления.
			const row = from.indexOf(part.row);
			part = row < 0 ? null : { ...part, row };
			previousRow = part?.row ?? null;
		}
		editor.edit(
			replaceBlock(editor.template, path, { ...block, body: { ...body, rows: next } as Body }),
			field === undefined ? undefined : `${key}.${field}`,
			part
		);
	}

	function setGrid(grid: boolean) {
		if (!block || !body) return;
		editor.edit(replaceBlock(editor.template, path, { ...block, body: { ...body, grid } as Body }));
	}

	function change(i: number, patch: Partial<FieldRow>, field?: keyof FieldRow) {
		if (!body) return;
		setRows(
			body.rows.map((r, j) => (j === i ? { ...r, ...patch } : r)),
			field === undefined ? undefined : `${i}.${field}`
		);
	}

	function add() {
		if (!body) return;
		ids = [...ids, ...fresh(1)];
		setRows([...body.rows, { label: '', value: '', hide_if_empty: false, bold: false }]);
	}

	function applyOrder(order: number[]) {
		if (!body || body.rows.length !== ids.length) return;
		const from = order.map((id) => ids.indexOf(id));
		if (from.some((i) => i < 0)) return;
		ids = order;
		setRows(
			from.map((i) => body.rows[i]!),
			undefined,
			from
		);
	}

	function remove(i: number) {
		applyOrder(ids.filter((_, j) => j !== i));
	}

	function reorder(order: number[]) {
		if (order.length === ids.length) applyOrder(order);
	}
</script>

{#if body}
	<div class="props">
		<Switch label={t.grid} bind:checked={() => body.grid, setGrid} />
		<SortableList
			items={rows}
			key={(r) => r.id}
			label={(r) => r.row.label || t.fieldRow(r.i + 1)}
			row={item}
			onreorder={reorder}
		/>
		<div class="add">
			<Button icon={Plus} disabled={full} onclick={add}>{t.addRow}</Button>
			{#if full}<span class="hint">{t.maxRows(MAX_ROWS)}</span>{/if}
		</div>
	</div>
{/if}

{#snippet item(r: { row: FieldRow; i: number })}
	<FieldRowProps
		kind={editor.template.kind}
		row={r.row}
		number={r.i + 1}
		onchange={(patch, field) => change(r.i, patch, field)}
		onremove={() => remove(r.i)}
	/>
{/snippet}

<style>
	.props {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.add {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.hint {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
