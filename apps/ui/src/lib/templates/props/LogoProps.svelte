<!-- The properties of the logo: its size in millimetres (the picture keeps its proportions within them)
     and the alignment. Without a logo on the server the block is not printed: the hint says so and leads
     to where it is uploaded. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { getLogoInfo } from '#lib/api/logo.js';
	import AlignField from './AlignField.svelte';
	import Callout from '#lib/ui/Callout.svelte';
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
		'logo'
	);
	const body = $derived(p.body);
	const { set } = p;
	/** False until the answer says there is none: no hint flashes meanwhile. */
	let missing = $state(false);

	onMount(() => {
		let alive = true;
		getLogoInfo().then(
			(info) => alive && (missing = info === null),
			// Unknown: the hint would be a guess.
			() => {}
		);
		return () => (alive = false);
	});
</script>

{#if body}
	<div class="props">
		<NumberField
			label={t.logoWidth}
			value={body.width_mm}
			min={5}
			max={200}
			onchange={(n) => n !== null && set({ width_mm: n }, 'width_mm')}
		/>
		<NumberField
			label={t.logoHeight}
			value={body.height_mm}
			min={5}
			max={100}
			onchange={(n) => n !== null && set({ height_mm: n }, 'height_mm')}
		/>
		<AlignField value={body.align} onchange={(align) => set({ align })} />
		{#if missing}
			<Callout tone="info">
				{t.logoMissing}
				<a href={resolve('settings/documents')}>{t.documentsSettingsLink}</a>
			</Callout>
		{/if}
	</div>
{/if}

<style>
	.props {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
</style>
