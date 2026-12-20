<!-- The properties of an empty space: its height in millimetres. -->
<script lang="ts">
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
		'spacer'
	);
	const body = $derived(p.body);
	const { set } = p;
</script>

{#if body}
	<NumberField
		label={t.spacerMm}
		value={body.mm}
		min={0}
		max={200}
		onchange={(n) => n !== null && set({ mm: n }, 'mm')}
	/>
{/if}
