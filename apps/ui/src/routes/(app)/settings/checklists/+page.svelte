<script lang="ts">
	import { onMount } from 'svelte';
	import type { ChecklistTemplates } from '$api/ChecklistTemplates';
	import { app } from '#lib/app/context.svelte.js';
	import { loadTemplates } from '#lib/api/checklists.js';
	import { errorReason } from '#lib/api/client.js';
	import { combineTemplates } from '#lib/checklists/suggestions.js';
	import TemplateLibrary from '#lib/checklists/TemplateLibrary.svelte';
	import { ru } from '#lib/i18n/ru.js';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';

	let library = $state.raw<ChecklistTemplates>();
	let error = $state('');
	const templates = $derived(combineTemplates(library?.templates ?? []));
	async function load() {
		error = '';
		try {
			library = await loadTemplates();
		} catch (e) {
			error = errorReason(e);
		}
	}
	onMount(() => void load());
</script>

<div class="heading">
	<h1>{ru.settings.checklists}</h1>
	<HelpHint title={ru.settings.checklists} text={ru.help.checklists} />
</div>
{#if !app.can('settings_manage')}
	<Callout tone="info">{ru.settings.readOnly}</Callout>
{/if}
{#if error}
	<Callout tone="danger">
		Не удалось загрузить шаблоны. {error}
		{#snippet actions()}<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button
			>{/snippet}
	</Callout>
{:else if library}
	<TemplateLibrary settings {library} {templates} onchange={(next) => (library = next)} />
{:else}
	<Skeleton height="2rem" />
{/if}

<style>
	.heading {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
</style>
