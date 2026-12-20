<script lang="ts">
	import NumberField from './NumberField.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import AlignField from './AlignField.svelte';
	import { ru } from '#lib/i18n/ru.js';
	import type { TemplateEditor } from '../editor.svelte.js';
	import type { BlockPath } from '../ops.js';
	import { blockProps } from './block-props.svelte.js';

	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();

	const t = ru.templates;
	const p = blockProps(
		() => editor,
		() => path,
		'pattern'
	);
	const body = $derived(p.body);
	const { set } = p;
</script>

{#if body}
	<Callout tone="warning">{t.patternWarning}</Callout>
	<NumberField
		label={t.patternSize}
		value={body.size_mm}
		min={10}
		max={100}
		onchange={(n) => n !== null && set({ size_mm: n }, 'size_mm')}
	/>
	<AlignField value={body.align} onchange={(align) => set({ align })} />
{/if}
