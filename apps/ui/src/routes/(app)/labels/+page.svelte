<script lang="ts">
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from '#lib/ui/Callout.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Labels from '#lib/labels/Labels.svelte';
</script>

<svelte:head><title>{ru.app.labels} · MyWork</title></svelte:head>

<main>
	{#if !app.labelsSupported}
		<Callout tone="info">Чтобы работать с этикетками, обновите сервер MyWork.</Callout>
	{:else if !app.can('labels_print') && !app.can('labels_manage')}
		<Callout tone="warning">Для доступа к этикеткам нужны права на печать или управление.</Callout>
	{:else if app.labelsEnabled}
		{#key app.labelScope + ':' + app.me.user_id}
			<Labels canPrint={app.can('labels_print')} manage={app.can('labels_manage')} />
		{/key}
	{:else if app.labelsError}
		<Callout tone="danger">{app.labelsError}</Callout>
		<Button onclick={() => void app.refreshLabels()}>Проверить доступ</Button>
	{:else if app.labelsLoaded}
		<Callout tone="info"
			>Ответственный сотрудник может включить раздел «Этикетки» в настройках печати.</Callout
		>
	{:else}<div role="status">Проверяем доступ…</div>{/if}
</main>

<style>
	main {
		padding: var(--space-4) var(--space-5) var(--space-8);
		max-width: 94rem;
		margin-inline: auto;
	}
	:global([data-width='xs']) main {
		padding: var(--space-2) var(--space-2) var(--space-6);
	}
</style>
