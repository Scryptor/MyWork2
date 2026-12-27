<script lang="ts">
	import { getContext } from 'svelte';
	import type { Template } from '$api/Template';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import { resolveText, SHEET_TEXT, type SheetText } from './sheet-text.js';
	import type { SheetPart } from './sheet-geometry.js';

	let {
		template,
		part,
		row = null
	}: { template: Template; part: SheetPart['part']; row?: number | null } = $props();
	const tools = getContext<SheetText | undefined>(SHEET_TEXT);
	const target = $derived(
		tools?.path && tools.fields
			? resolveText(template, { path: tools.path, part, row }, tools.fields)
			: null
	);
</script>

{#if tools && target}
	{#each target.groups as group (group)}
		<Button size="sm" disabled={!tools.enabled} onclick={() => tools.open(target, group)}>
			{ru.templates.editTerms(
				group === 'intake' ? ru.settings.intakeTerms : ru.settings.issueTerms
			)}
		</Button>
	{/each}
{/if}
