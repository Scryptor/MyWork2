<script lang="ts">
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import ArrowRight from '@lucide/svelte/icons/arrow-right';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import type { EditorRegion } from '$api/EditorRegion';

	let {
		target,
		onstep,
		ontable
	}: {
		target: EditorRegion;
		onstep: (key: string, shift: boolean) => void;
		ontable: () => void;
	} = $props();
	const t = ru.templates;
	const directions = { ArrowLeft, ArrowUp, ArrowDown, ArrowRight };
	const keys = Object.keys(directions) as Array<keyof typeof directions>;
	const row = $derived(target.row !== null);
</script>

<div class="commands" title={row ? t.sheetRowStep : t.sheetStep}>
	{#if row}
		<Button size="sm" onclick={ontable}>{t.sheetTable}</Button>
	{/if}
	{#each keys as key (key)}
		{#if !row || key === 'ArrowUp' || key === 'ArrowDown'}
			<IconButton
				size="sm"
				label={t.sheetArrows[key]}
				icon={directions[key]}
				shortcut={key}
				onclick={(event) => onstep(key, event.shiftKey)}
			/>
		{/if}
	{/each}
</div>

<style>
	.commands {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	@media (pointer: coarse) {
		.commands :global(svg.lucide) {
			width: 1.25rem;
			height: 1.25rem;
		}
	}
</style>
