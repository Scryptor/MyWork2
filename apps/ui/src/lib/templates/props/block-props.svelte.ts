import { getContext } from 'svelte';
import { SHEET_TEXT, type SheetText } from '../sheet-text.js';
import type { BlockBody } from '$api/BlockBody';
import type { TemplateEditor } from '../editor.svelte.js';
import { blockAt, replaceBlock, type BlockPath } from '../ops.js';

type Body<T extends BlockBody['type']> = Extract<BlockBody, { type: T }>;

function isBody<T extends BlockBody['type']>(body: BlockBody, type: T): body is Body<T> {
	return body.type === type;
}

/** После отмены по тому же пути может оказаться блок другого типа. */
export function blockProps<T extends BlockBody['type']>(
	editor: () => TemplateEditor,
	path: () => BlockPath,
	type: T
) {
	const tools = getContext<SheetText | undefined>(SHEET_TEXT);
	const block = $derived(blockAt(editor().template, path()));
	const body = $derived(block && isBody(block.body, type) ? block.body : null);

	function set(patch: Partial<Omit<Body<T>, 'type'>>, field?: string) {
		if (!block || !body) return;
		const target = editor();
		const at = path();
		const next = { ...block, body: { ...body, ...patch } };
		if (tools && target.sheet && field === 'text' && isBody(next.body, 'text')) {
			tools.change({ path: at, part: 'text', row: null }, next.body.text);
			return;
		}
		// Ввод в одном поле до паузы отменяется за один шаг.
		target.edit(
			replaceBlock(target.template, at, next),
			field === undefined ? undefined : `${at.join('.')}.${field}`
		);
	}

	return {
		get block() {
			return block;
		},
		get body() {
			return body;
		},
		set
	};
}
