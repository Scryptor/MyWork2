<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import Folder from '@lucide/svelte/icons/folder';
	import FolderOpen from '@lucide/svelte/icons/folder-open';
	import Info from '@lucide/svelte/icons/info';
	import User from '@lucide/svelte/icons/user';
	import { onMount, untrack } from 'svelte';
	import type { Client } from '$api/Client';
	import type { Order } from '$api/Order';
	import { listClientFolders } from '#lib/api/attachments.js';
	import { errorReason } from '#lib/api/client.js';
	import { getOrder } from '#lib/api/orders.js';
	import { app } from '#lib/app/context.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatBytes } from '#lib/format/bytes.js';
	import { displayName } from '#lib/format/index.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import { status } from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import OrderFiles from './OrderFiles.svelte';
	import type { OrderMedia } from './photos.svelte.js';
	import { deviceOf } from './view.js';
	import { openOrderFiles, type OrderFolder } from './work-files.svelte.js';

	let {
		open = $bindable(),
		kind,
		id,
		order,
		client,
		media
	}: {
		open: boolean;
		kind: 'order' | 'client';
		id: number;
		order?: Order;
		client?: Client | null;
		media?: OrderMedia;
	} = $props();

	const t = ru.folders;
	const badgeId = $props.id();
	const source = untrack(() => (kind === 'order' ? id : order?.id));
	const customer = untrack(() => (kind === 'client' ? id : order?.client_id));
	const canBrowse = $derived(customer !== undefined && app.can('clients_view'));
	const customerName = $derived(client ? displayName(client.full_name) : '');
	let local = $state(false);
	let ids = $state.raw<number[]>([]);
	let pending = $state(false);
	let error = $state('');
	let active = $state<number | null>(untrack(() => (kind === 'order' ? id : null)));
	let folder = $state.raw<OrderFolder | null>(null);
	let linked = $state.raw<Order | null>(null);
	let loadingOrder = $state(false);
	const selectedOrder = $derived(
		order?.id === active ? order : linked?.id === active ? linked : null
	);
	const device = $derived(selectedOrder ? deviceOf(selectedOrder) : '');
	const editable = $derived(app.can('orders_edit') && !loadingOrder && !selectedOrder?.deleted_at);
	let path = $state('');
	const title = $derived(active === null ? t.clientTitle(customer ?? id) : t.orderTitle(active));
	const directories = $derived(
		(folder?.files ?? [])
			.filter((file) => file.directory)
			.map((file) => file.name)
			.sort((a, b) => a.localeCompare(b, 'ru', { numeric: true }))
	);
	const items = $derived(
		(folder?.files ?? []).filter(
			(file) =>
				!file.directory && file.name.slice(0, Math.max(0, file.name.lastIndexOf('/'))) === path
		)
	);
	const summary = $derived(
		`${countLabel(items.length, ru.media.fileForms)} · ${formatBytes(items.reduce((total, file) => total + file.size, 0))}`
	);

	onMount(() => {
		if (canBrowse) void loadOrders();
		if (isTauri() && app.can('orders_edit')) {
			void status()
				.then((net) => {
					local = net.mode === 'local' || net.mode === 'host';
				})
				.catch(() => {
					local = false;
				});
		}
	});

	let read = 0;
	async function loadOrders() {
		if (customer === undefined || !canBrowse) return;
		const mine = ++read;
		pending = true;
		error = '';
		try {
			const orders = await listClientFolders(customer);
			if (read !== mine) return;
			ids =
				source !== undefined && orders.includes(source)
					? [source, ...orders.filter((n) => n !== source)]
					: orders;
		} catch (e) {
			if (read === mine) error = errorReason(e);
		} finally {
			if (read === mine) pending = false;
		}
	}

	function select(next: number | null, directory = '') {
		path = directory;
		active = next;
	}
	$effect(() => {
		const selected = active;
		linked = null;
		loadingOrder = false;
		if (selected === null) {
			folder = null;
			return;
		}
		const current = untrack(() => openOrderFiles(selected));
		folder = current;
		const shown = untrack(() => order);
		const controller = new AbortController();
		if (shown?.id !== selected) {
			loadingOrder = true;
			void getOrder(selected, controller.signal)
				.then((result) => {
					if (!controller.signal.aborted && result.id === selected) linked = result;
				})
				.catch(() => {})
				.finally(() => {
					if (!controller.signal.aborted) loadingOrder = false;
				});
		}
		return () => {
			controller.abort();
			current.detach();
		};
	});
</script>

<Dialog
	bind:open
	{title}
	size="xl"
	icon={FolderOpen}
	detail={display.phone ? undefined : active === null ? customerName : device}
>
	<div class="layout" class:narrow={display.narrow}>
		{#if canBrowse && (!display.narrow || active === null)}
			<nav aria-label={t.tree}>
				<button type="button" class="node" aria-label={t.up} onclick={() => select(null)}>
					<ChevronDown size={14} aria-hidden="true" />
					<User size={16} aria-hidden="true" />
					<span>{customerName || ru.order.clientNumber(customer!)}</span>
				</button>
				{#if error}
					<Callout title={t.loadFailed} tone="danger"
						>{error}
						{#snippet actions()}<Button size="sm" onclick={() => void loadOrders()}
								>{ru.common.retry}</Button
							>{/snippet}
					</Callout>
				{:else if !ids.length}
					<p class="muted">{pending ? ru.common.loading : t.empty}</p>
				{/if}
				{#each ids as number (number)}
					{@const selected = active === number}
					<button
						type="button"
						class="node order"
						class:current={number === source}
						class:active={selected && !path}
						aria-label={t.child(number)}
						aria-describedby={number === source ? badgeId : undefined}
						aria-current={selected && !path ? 'page' : undefined}
						onclick={() => select(number)}
					>
						{#if selected}
							<ChevronDown size={14} aria-hidden="true" /><FolderOpen
								size={16}
								aria-hidden="true"
							/>
						{:else}
							<ChevronRight size={14} aria-hidden="true" /><Folder size={16} aria-hidden="true" />
						{/if}
						<span>{t.child(number)}</span>
						{#if number === source}<span id={badgeId} class="badge">{t.current}</span>{/if}
					</button>
					{#if selected && directories.length}
						<div class="branches">
							{#each directories as directory (directory)}
								<button
									type="button"
									class="node"
									class:active={directory === path}
									aria-current={directory === path ? 'page' : undefined}
									style:--depth={Math.min(4, directory.split('/').length - 1)}
									title={directory}
									onclick={() => select(number, directory)}
								>
									{#if directory === path}
										<FolderOpen size={16} aria-hidden="true" />
									{:else}
										<Folder size={16} aria-hidden="true" />
									{/if}
									<span>{directory.slice(directory.lastIndexOf('/') + 1)}</span>
								</button>
							{/each}
						</div>
					{/if}
				{/each}
			</nav>
		{/if}
		{#if folder && folder.id === active}
			<div class="main">
				{#if display.narrow && canBrowse}
					<Button size="sm" variant="ghost" onclick={() => select(null)}>{t.up}</Button>
					{#if source && active === source}<span class="badge">{t.current}</span>{/if}
				{/if}
				{#key folder}
					<OrderFiles
						orderId={folder.id}
						shared={folder}
						media={active === source ? media : undefined}
						bind:path
						readonly={!editable}
						dialog
						{local}
						onrefresh={loadOrders}
					/>
				{/key}
			</div>
		{:else if active === null && !display.narrow}
			<p class="prompt">{t.prompt}</p>
		{/if}
	</div>
	{#snippet footer()}
		<div class="note"><Info size={16} aria-hidden="true" />{t.backup}</div>
		{#if active !== null && !folder?.loading}<span class="num total">{summary}</span>{/if}
	{/snippet}
</Dialog>

<style>
	.layout {
		display: flex;
		min-height: calc(8 * var(--space-12));
	}
	nav {
		box-sizing: border-box;
		flex: 0 0 calc(var(--sidebar-width) + var(--space-10));
		min-width: 0;
		background: var(--surface-2);
		border-inline-end: 1px solid var(--border);
		padding: var(--space-3) var(--space-2);
	}
	.narrow nav {
		flex: 1;
		border: 0;
	}
	.main {
		flex: 1;
		min-width: 0;
		padding: var(--space-4);
	}
	.narrow .main {
		padding: var(--space-3);
	}
	.node {
		display: flex;
		align-items: center;
		gap: var(--space-1-5);
		padding: var(--space-1) var(--space-1-5);
		box-sizing: border-box;
		min-height: max(var(--row-height), var(--control-md));
		width: 100%;
		text-align: left;
		color: var(--text);
		background: transparent;
		border: 0;
		border-radius: var(--radius-sm);
		font: inherit;
		font-weight: 500;
		cursor: pointer;
	}
	.node:hover {
		background: var(--surface-3);
	}
	.node span {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.node :global(svg),
	.note :global(svg) {
		flex: none;
		color: var(--text-3);
	}
	.node.order {
		padding-inline-start: var(--space-5);
	}
	.node.current {
		color: var(--accent-text);
		font-weight: 600;
	}
	.badge {
		display: inline-block;
		background: var(--accent-soft);
		color: var(--accent-text);
		border-radius: var(--radius-sm);
		padding: var(--space-0-5) var(--space-1-5);
		font-size: var(--text-xs);
		font-weight: 500;
	}
	.node .badge {
		flex: none;
		margin-inline-start: auto;
	}
	.branches {
		border-inline-start: 1px solid var(--border);
		margin-inline-start: var(--space-10);
		padding-inline-start: var(--space-1);
	}
	.branches .node {
		padding-inline-start: calc(var(--space-2) + var(--depth) * var(--space-3));
	}
	.node.active,
	.node.active:hover {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
	}
	.node.active :global(svg) {
		color: var(--accent-text);
	}
	.node.active .badge {
		background: var(--surface);
	}
	.note,
	.total,
	.muted,
	.prompt {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.note {
		display: flex;
		align-items: center;
		gap: var(--space-1-5);
		margin-inline-end: auto;
	}
	.prompt {
		margin: auto;
		padding: var(--space-4);
	}
</style>
