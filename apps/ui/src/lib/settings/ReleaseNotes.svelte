<!-- Заметки приходят из выпуска. Только разметка, которую создаёт компонент.
	 HTML, адреса и картинки из заметок никогда не загружаются. -->
<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	let { notes }: { notes: string } = $props();

	type Line = { type: 'heading' | 'paragraph'; text: string } | { type: 'list'; items: string[] };
	function lines(text: string): Line[] {
		const result: Line[] = [];
		for (const source of text.split('\n')) {
			const line = source.trim();
			if (!line) continue;
			const heading = /^#{1,6}\s+(.+)$/.exec(line);
			const bullet = /^[-*+]\s+(.+)$/.exec(line);
			if (heading) result.push({ type: 'heading', text: heading[1]! });
			else if (bullet) {
				const last = result.at(-1);
				if (last?.type === 'list') last.items.push(bullet[1]!);
				else result.push({ type: 'list', items: [bullet[1]!] });
			} else result.push({ type: 'paragraph', text: line });
		}
		return result;
	}
</script>

{#snippet inline(text: string)}
	{#each text.split(/(\*\*[^*]+\*\*|`[^`]+`)/) as part, index (index)}
		{#if index % 2 === 0}{part}{:else if part.startsWith('`')}<code>{part.slice(1, -1)}</code
			>{:else}<strong>{part.slice(2, -2)}</strong>{/if}
	{/each}
{/snippet}

<div class="notes">
	{#each lines(notes) as line, index (index)}
		{#if line.type === 'list'}
			<ul>
				{#each line.items as item, i (i)}<li>{@render inline(item)}</li>{/each}
			</ul>
		{:else if line.type === 'heading'}
			<h3>{@render inline(line.text)}</h3>
		{:else}
			<p>{@render inline(line.text)}</p>
		{/if}
	{:else}
		<p>{ru.updates.noNotes}</p>
	{/each}
</div>

<style>
	.notes {
		display: grid;
		gap: var(--space-2);
		overflow-wrap: anywhere;
		font-size: var(--text-md);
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
	code {
		background: var(--surface-3);
		padding: 0 var(--space-1);
		border-radius: var(--radius-sm);
	}
</style>
