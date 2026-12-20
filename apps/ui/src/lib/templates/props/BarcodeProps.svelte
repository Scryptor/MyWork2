<!-- The properties of a barcode: the height of the bars, the digits under them, the alignment, and the two ways to grow it. A column holds no barcode that fills the height. -->
<script lang="ts">
	import AlignField from './AlignField.svelte';
	import Switch from '#lib/ui/Switch.svelte';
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
		'barcode'
	);
	const body = $derived(p.body);
	const { set } = p;

	/** A barcode of a column: `fill` is not allowed there. */
	const inColumn = $derived(path.length === 3);
</script>

{#if body}
	<div class="props">
		<NumberField
			label={t.barcodeHeight}
			value={body.height_mm}
			min={4}
			max={60}
			onchange={(n) => n !== null && set({ height_mm: n }, 'height_mm')}
		/>
		<Switch label={t.barcodeDigits} bind:checked={() => body.digits, (v) => set({ digits: v })} />
		<AlignField value={body.align} onchange={(align) => set({ align })} />
		<Switch
			label={t.barcodeStretch}
			bind:checked={() => body.stretch, (v) => set({ stretch: v })}
		/>
		<Switch
			label={t.barcodeFill}
			hint={inColumn ? t.barcodeFillInColumn : t.barcodeFillHint}
			disabled={inColumn}
			bind:checked={() => body.fill, (v) => set({ fill: v })}
		/>
	</div>
{/if}

<style>
	.props {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
</style>
