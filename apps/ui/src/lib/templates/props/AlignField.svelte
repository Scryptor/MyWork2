<script lang="ts">
	import type { Align } from '$api/Align';
	import { ru } from '#lib/i18n/ru.js';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';

	let {
		value,
		onchange,
		disabled = false,
		hint
	}: {
		value: Align;
		onchange: (value: Align) => void;
		disabled?: boolean;
		hint?: string;
	} = $props();
	const t = ru.templates;
	const options = (['left', 'center', 'right'] as const).map((value) => ({
		value,
		label: t.aligns[value]
	}));
</script>

<div class="field">
	<span class="label">{t.align}</span>
	<SegmentedControl
		label={t.align}
		{options}
		{disabled}
		{hint}
		bind:value={() => value, onchange}
	/>
</div>

<style>
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1-5);
	}
	.label {
		font-size: var(--text-sm);
		font-weight: 500;
	}
</style>
