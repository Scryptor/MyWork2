<script lang="ts">
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import type { OrderActions } from './actions.svelte.js';

	let { actions }: { actions: OrderActions } = $props();
</script>

{#if actions.canDelete}
	<Button
		icon={Trash2}
		style="color: var(--danger-text)"
		onclick={() => (actions.deleteOpen = true)}
	>
		{ru.order.deletion.button}
	</Button>
{/if}
