<script lang="ts">
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';

	let {
		compact = false,
		disabled = false,
		onclick
	}: { compact?: boolean; disabled?: boolean; onclick: () => void } = $props();
</script>

<Button
	icon={Trash2}
	variant={compact ? 'ghost' : 'secondary'}
	size={compact ? 'sm' : 'md'}
	style={disabled ? undefined : 'color: var(--danger-text)'}
	{disabled}
	{onclick}
>
	{ru.order.deletion.button}
</Button>
