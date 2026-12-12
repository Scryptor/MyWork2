<script lang="ts">
	import FolderOpen from '@lucide/svelte/icons/folder-open';
	import type { Client } from '$api/Client';
	import type { Order } from '$api/Order';
	import { display } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import FolderDialog from './FolderDialog.svelte';
	import type { OrderMedia } from './photos.svelte.js';

	let {
		kind,
		id,
		order,
		client,
		media,
		small = false,
		full = false
	}: {
		kind: 'order' | 'client';
		id: number;
		order?: Order;
		client?: Client | null;
		media?: OrderMedia;
		small?: boolean;
		full?: boolean;
	} = $props();

	const t = ru.folders;
	const label = $derived(kind === 'order' ? t.openOrder : t.openClient);
	let open = $state(false);
</script>

{#if full && display.cardColumns}
	<Button icon={FolderOpen} aria-label={label} onclick={() => (open = true)}
		>{kind === 'order' ? t.order : t.client}</Button
	>
{:else}
	<IconButton
		{label}
		icon={FolderOpen}
		size={small ? 'sm' : 'md'}
		variant={full ? 'secondary' : 'ghost'}
		onclick={() => (open = true)}
	/>
{/if}
{#if open}
	<FolderDialog {kind} {id} {order} {client} {media} bind:open />
{/if}
