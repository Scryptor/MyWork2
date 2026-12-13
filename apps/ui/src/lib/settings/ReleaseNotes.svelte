<!-- Заметки приходят из выпуска. Только разметка, которую создаёт компонент.
	 HTML, адреса и картинки из заметок никогда не загружаются. -->
<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import { releasePage } from '#lib/platform/updates.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { releaseNotes, type Block } from './releaseNotes.js';

	let {
		notes,
		compact = false,
		fallbackUrl
	}: { notes: string; compact?: boolean; fallbackUrl?: string } = $props();
	const content = $derived(releaseNotes(notes, compact));
	let expanded = $state(false);
</script>

{#snippet inline(text: string)}
	{#each text.split(/(\*\*[^*]+\*\*|`[^`]+`)/) as part, index (index)}
		{#if index % 2 === 0}{part}{:else if part.startsWith('`')}<code>{part.slice(1, -1)}</code
			>{:else}<strong>{part.slice(2, -2)}</strong>{/if}
	{/each}
{/snippet}

{#snippet sections(lines: Block[])}
	{#each lines as line, index (index)}
		{#if line.type === 'list'}
			<ul>
				{#each line.items as item, i (i)}<li>{@render inline(item)}</li>{/each}
			</ul>
		{:else if line.type === 'heading'}
			<h3>{@render inline(line.text)}</h3>
		{:else if line.type === 'warning'}
			<Callout tone="warning">{@render inline(line.text)}</Callout>
		{:else}
			<p>{@render inline(line.text)}</p>
		{/if}
	{:else}
		{#if fallbackUrl}
			<div><Button href={releasePage(fallbackUrl)}>{ru.updates.page}</Button></div>
		{:else}
			<p>{ru.updates.noNotes}</p>
		{/if}
	{/each}
{/snippet}

<div class="notes">
	{@render sections(!expanded && content.preview ? content.preview : content.main)}
	{#if content.more.length || content.preview}
		<details bind:open={expanded}>
			<summary>{ru.updates.allChanges}</summary>
			{#if expanded && content.more.length}
				<div class="notes">{@render sections(content.more)}</div>
			{/if}
		</details>
	{/if}
</div>

<style>
	.notes {
		display: grid;
		gap: var(--space-3);
		overflow-wrap: anywhere;
		font-size: var(--text-md);
	}
	summary {
		width: fit-content;
		border-radius: var(--radius-sm);
		cursor: pointer;
		color: var(--accent-text);
		font-weight: 500;
	}
	details .notes {
		padding-top: var(--space-3);
	}
	h3,
	p,
	ul {
		margin: 0;
	}
	h3 {
		font-size: var(--text-md);
		font-weight: 600;
	}
	h3:not(:first-child) {
		margin-top: var(--space-2);
	}
	ul {
		padding-inline-start: var(--space-5);
	}
	li + li {
		margin-top: var(--space-1-5);
	}
	code {
		background: var(--surface-3);
		padding: 0 var(--space-1);
		border-radius: var(--radius-sm);
	}
</style>
