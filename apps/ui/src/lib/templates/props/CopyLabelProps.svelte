<!-- The properties of the label of the copy («Экземпляр сервиса» / «клиента»): the alignment. -->
<script lang="ts">
	import AlignField from './AlignField.svelte';
	import type { TemplateEditor } from '../editor.svelte.js';
	import type { BlockPath } from '../ops.js';
	import { blockProps } from './block-props.svelte.js';

	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();

	const p = blockProps(
		() => editor,
		() => path,
		'copy_label'
	);
	const body = $derived(p.body);
	const { set } = p;
</script>

{#if body}
	<AlignField value={body.align} onchange={(align) => set({ align })} />
{/if}
