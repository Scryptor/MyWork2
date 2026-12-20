<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import Kbd from '#lib/ui/Kbd.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import type { createListFilter } from './list-filter.svelte.js';

	let {
		filter,
		label,
		placeholder
	}: {
		filter: ReturnType<typeof createListFilter>;
		label: string;
		placeholder: string;
	} = $props();
</script>

<TextInput
	type="search"
	ariaLabel={label}
	{placeholder}
	autocomplete="off"
	bind:value={filter.text}
	bind:ref={filter.ref}
	focusShortcut={workspaceKeys.value.filter}
	oninput={filter.typed}
>
	{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
	{#snippet suffix()}<Kbd shortcut={workspaceKeys.value.filter} />{/snippet}
</TextInput>
