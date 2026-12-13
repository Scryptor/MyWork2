<script lang="ts">
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import Download from '@lucide/svelte/icons/download';
	import File from '@lucide/svelte/icons/file';
	import FileArchive from '@lucide/svelte/icons/file-archive';
	import FileDigit from '@lucide/svelte/icons/file-digit';
	import Folder from '@lucide/svelte/icons/folder';
	import HardDrive from '@lucide/svelte/icons/hard-drive';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import type { OrderFile } from '$api/OrderFile';
	import { formatBytes } from '#lib/format/bytes.js';
	import { ru } from '#lib/i18n/ru.js';
	import IconButton from './IconButton.svelte';
	import Spinner from './Spinner.svelte';

	let {
		files,
		onopen,
		fileAction,
		ondownload,
		ondelete
	}: {
		files: OrderFile[];
		onopen: (path: string) => void;
		fileAction?: (
			file: OrderFile
		) => { label: string; run: () => void; busy?: boolean } | undefined;
		ondownload: (path: string) => void;
		ondelete?: (file: OrderFile) => void;
	} = $props();

	type Sort = 'name' | 'size';
	let sort = $state<Sort>('name');
	let desc = $state(false);
	const collator = new Intl.Collator('ru', { numeric: true });
	const rows = $derived(
		[...files].sort((a, b) => {
			if (a.directory !== b.directory) return a.directory ? -1 : 1;
			const bySize = sort === 'size' && !a.directory ? a.size - b.size : 0;
			return (desc ? -1 : 1) * (bySize || collator.compare(a.name, b.name));
		})
	);
	const Arrow = $derived(desc ? ArrowDown : ArrowUp);
	function change(field: Sort) {
		desc = field === sort && !desc;
		sort = field;
	}
	function icon(entry: OrderFile) {
		if (entry.directory) return Folder;
		if (/\.(zip|7z|rar|gz|tar)$/i.test(entry.name)) return FileArchive;
		if (/\.(bin|rom|hex|brd)$/i.test(entry.name)) return FileDigit;
		if (/\.(img|dmg|iso)$/i.test(entry.name)) return HardDrive;
		return File;
	}
</script>

{#snippet heading(field: Sort)}
	<button type="button" class="sort" aria-pressed={field === sort} onclick={() => change(field)}>
		{ru.folders[field]}
		{#if field === sort}<Arrow size={14} aria-hidden="true" />{/if}
	</button>
{/snippet}

<div class="list" class:editable={!!ondelete}>
	<div class="row heading">
		{@render heading('name')}
		{@render heading('size')}
	</div>
	<ul aria-label={ru.media.files}>
		{#each rows as file (file.name)}
			{@const name = file.name.slice(file.name.lastIndexOf('/') + 1)}
			{@const Icon = icon(file)}
			<li class="row">
				{#if file.directory}
					<button type="button" class="name directory" onclick={() => onopen(file.name)}>
						<Folder size={18} aria-hidden="true" />
						<span>{name}</span>
					</button>
				{:else}
					{@const action = fileAction?.(file)}
					<button
						type="button"
						class="name"
						class:archive={Icon === FileArchive}
						class:binary={Icon === FileDigit}
						title={action?.label ?? ru.media.download}
						disabled={action?.busy}
						onclick={action?.run ?? (() => ondownload(file.name))}
					>
						{#if action?.busy}<Spinner size="sm" />{:else}<Icon size={18} aria-hidden="true" />{/if}
						<span>{name}</span>
					</button>
					<span class="size num">{formatBytes(file.size)}</span>
				{/if}
				<div class="actions">
					{#if !file.directory}
						<IconButton
							label="{ru.media.download}: {name}"
							icon={Download}
							onclick={() => ondownload(file.name)}
						/>
					{/if}
					{#if ondelete}
						<IconButton
							label="{file.directory ? ru.folders.deleteFolder : ru.media.deleteFile}: {name}"
							icon={Trash2}
							onclick={() => ondelete(file)}
						/>
					{/if}
				</div>
			</li>
		{/each}
	</ul>
</div>

<style>
	.list {
		--actions: var(--control-md);
	}
	.editable {
		--actions: calc(2 * var(--control-md) + var(--space-1));
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) calc(2 * var(--space-10)) var(--actions);
		align-items: center;
		column-gap: var(--space-2);
		padding: var(--space-1-5) var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.heading {
		background: var(--surface-2);
		border-radius: var(--radius-sm) var(--radius-sm) 0 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.actions,
	.sort,
	.name {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		min-width: 0;
	}
	.actions {
		grid-column: 3;
		justify-content: flex-end;
	}
	button {
		color: inherit;
		font: inherit;
		font-weight: 500;
		background: transparent;
		border: 0;
		padding: 0;
		cursor: pointer;
		text-align: left;
	}
	button:hover:enabled {
		color: var(--accent-text);
		text-decoration: underline;
	}
	.name {
		gap: var(--space-2);
		font-weight: inherit;
		overflow-wrap: anywhere;
	}
	.name :global(svg) {
		flex: none;
		color: var(--text-2);
	}
	.directory :global(svg) {
		color: var(--accent);
	}
	.archive :global(svg) {
		color: var(--warning-text);
	}
	.binary :global(svg) {
		color: var(--info-text);
	}
	.size {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) .row {
		padding-inline: 0;
		column-gap: var(--space-1);
		grid-template-columns: minmax(0, 1fr) calc(2 * var(--space-8)) var(--actions);
	}
</style>
