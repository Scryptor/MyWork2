<!-- The properties of the signatures: the text under the left and under the right line. -->
<script lang="ts">
	import Textarea from '#lib/ui/Textarea.svelte';
	import TermsButtons from '../TermsButtons.svelte';
	import InsertField from '../InsertField.svelte';
	import { ru } from '#lib/i18n/ru.js';
	import type { TemplateEditor } from '../editor.svelte.js';
	import type { BlockPath } from '../ops.js';
	import { blockProps } from './block-props.svelte.js';

	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();

	const t = ru.templates;
	const p = blockProps(
		() => editor,
		() => path,
		'signatures'
	);
	const body = $derived(p.body);
	const { set } = p;

	let leftField = $state<HTMLTextAreaElement | null>(null);
	let rightField = $state<HTMLTextAreaElement | null>(null);
</script>

{#if body}
	<div class="props">
		<div class="one">
			<Textarea
				minRows={1}
				label={t.signatureLeft}
				maxlength={200}
				bind:ref={leftField}
				bind:value={() => body.left, (v) => set({ left: v }, 'left')}
			/>
			<InsertField
				kind={editor.template.kind}
				name={t.signatureLeft}
				target={leftField}
				value={body.left}
				onchange={(v) => set({ left: v }, 'left')}
			/>
			<TermsButtons template={editor.template} part="signature_left" />
		</div>
		<div class="one">
			<Textarea
				minRows={1}
				label={t.signatureRight}
				maxlength={200}
				bind:ref={rightField}
				bind:value={() => body.right, (v) => set({ right: v }, 'right')}
			/>
			<InsertField
				kind={editor.template.kind}
				name={t.signatureRight}
				target={rightField}
				value={body.right}
				onchange={(v) => set({ right: v }, 'right')}
			/>
			<TermsButtons template={editor.template} part="signature_right" />
		</div>
	</div>
{/if}

<style>
	.props {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.one {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
</style>
