<script lang="ts">
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import { onMount } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import type { Role } from '$api/Role';
	import type { User } from '$api/User';
	import { listRoles, listUsers } from '#lib/api/users.js';
	import { errorMessage, signInAgain } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { clearLoginNotices, queueLoginNotice } from '#lib/app/login-notice.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { matchesQuery } from '#lib/format/search.js';
	import { ru } from '#lib/i18n/ru.js';
	import UserAddDialog from '#lib/settings/UserAddDialog.svelte';
	import UserEditDialog from '#lib/settings/UserEditDialog.svelte';
	import UserMergeDialog from '#lib/settings/UserMergeDialog.svelte';
	import { signInLine, userListTitles, userTitle } from '#lib/settings/users.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import RowCheck from '#lib/ui/table/RowCheck.svelte';
	import SelectionBar from '#lib/ui/table/SelectionBar.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.users;
	const allowed = $derived(app.can('users_manage'));

	let users = $state.raw<User[]>([]);
	let roles = $state.raw<Role[]>([]);
	let loading = $state(true);
	let failure = $state<string | null>(null);
	let adding = $state(false);
	let editingId = $state<number | null>(null);
	let query = $state('');
	let merging = $state(false);
	const selected = new SvelteSet<number>();

	const roleName = (id: number) => roles.find((r) => r.id === id)?.name ?? '';
	const titles = $derived(userListTitles(users));
	const byName = (a: User, b: User) =>
		userTitle(a).localeCompare(userTitle(b), 'ru', { sensitivity: 'base' });
	const visible = $derived(
		users.filter((u) => matchesQuery(`${u.display_name} ${u.login}`, query))
	);
	const active = $derived(visible.filter((u) => u.active).sort(byName));
	const disabled = $derived(visible.filter((u) => !u.active).sort(byName));
	const editing = $derived(users.find((u) => u.id === editingId));
	// Поиск не снимает галочки. В диалоге видны и те, кого скрыл фильтр.
	const chosen = $derived(users.filter((u) => selected.has(u.id)));

	function toggle(id: number) {
		if (selected.has(id)) selected.delete(id);
		else selected.add(id);
	}

	function put(u: User) {
		users = users.some((x) => x.id === u.id)
			? users.map((x) => (x.id === u.id ? u : x))
			: [...users, u];
	}

	function merged(user: User) {
		const own = chosen.some((u) => u.id === app.me.user_id);
		users = users.filter((u) => !selected.has(u.id));
		put(user);
		query = '';
		selected.clear();
		if (own || (app.me.open_mode && user.active && user.can_sign_in && user.has_password)) {
			clearLoginNotices();
			queueLoginNotice({ message: t.signInAfterMerge, tone: 'success' });
			signInAgain();
			return;
		}
		toast.show({ message: t.merged(userTitle(user)), tone: 'success' });
		// В заказах мог смениться мастер по умолчанию.
		void app.refreshCatalogs().catch(() => {});
	}

	async function load() {
		if (!allowed) return;
		loading = true;
		failure = null;
		try {
			[users, roles] = await Promise.all([listUsers(), listRoles()]);
			for (const id of selected) {
				if (!users.some((u) => u.id === id)) selected.delete(id);
			}
		} catch (e) {
			failure = errorMessage(e);
		} finally {
			loading = false;
		}
	}

	onMount(load);
</script>

<header>
	<h1>{ru.settings.users}</h1>
	{#if allowed}
		<Button icon={Plus} variant="primary" aria-label={t.add} onclick={() => (adding = true)}>
			{display.phone ? t.create : t.add}
		</Button>
	{/if}
</header>

{#if !allowed}
	<Callout tone="info">{t.rights}</Callout>
{:else if failure}
	<Callout tone="danger">
		{t.loadFailed}: {failure}
		{#snippet actions()}
			<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>
		{/snippet}
	</Callout>
{:else if loading}
	<Skeleton height="2rem" />
{:else if users.length === 0}
	<EmptyState title={t.empty} />
{:else}
	<div class="search">
		<TextInput
			type="search"
			ariaLabel={t.search}
			placeholder={t.search}
			autocomplete="off"
			bind:value={query}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
			{#snippet suffix()}<span class="num">{visible.length} / {users.length}</span>{/snippet}
		</TextInput>
	</div>
	{#snippet group(list: User[], label: string)}
		<Card padding="none">
			<ul aria-label={label}>
				{#each list as u (u.id)}
					{@const title = titles.get(u.id) ?? userTitle(u)}
					{@const role = roleName(u.role_id)}
					<li class:selected={selected.has(u.id)} class:muted={!u.active}>
						<RowCheck
							checked={selected.has(u.id)}
							label={t.select(title)}
							onclick={() => toggle(u.id)}
						/>
						<button
							type="button"
							class="row"
							aria-label={t.edit(title)}
							onclick={() => (editingId = u.id)}
						>
							<span class="name">
								{title}
								{#if u.id === app.me.user_id}<Badge>{t.you}</Badge>{/if}
							</span>
							<span>{signInLine(u)}</span>
							<span class="tags">
								{#if !u.is_master || role !== t.master}<span>{role}</span>{/if}
								{#if u.is_master}<Badge tone="accent">{t.master}</Badge>{/if}
							</span>
							<ChevronRight size={16} aria-hidden="true" />
						</button>
					</li>
				{/each}
			</ul>
		</Card>
	{/snippet}
	{#if active.length > 0}{@render group(active, t.list)}{/if}
	{#if disabled.length > 0}
		<h2>{t.disabledGroup}</h2>
		{@render group(disabled, t.disabledGroup)}
	{/if}
	{#if visible.length === 0}
		<EmptyState title={ru.common.nothingFound} />
	{/if}
	{#if chosen.length}
		<div class="selection">
			<SelectionBar count={chosen.length} onclear={() => selected.clear()}>
				<Button
					size="sm"
					variant="primary"
					disabled={chosen.length < 2}
					onclick={() => (merging = true)}
				>
					{ru.merge.action}
				</Button>
			</SelectionBar>
		</div>
	{/if}
{/if}

{#if adding}
	<UserAddDialog
		{roles}
		oncreated={(u) => {
			query = '';
			put(u);
		}}
		bind:open={adding}
	/>
{/if}
{#if allowed && editing}
	<UserEditDialog
		user={editing}
		{roles}
		onchanged={(user) => {
			put(user);
			if (user.id === app.me.user_id) void app.refreshMe().catch(() => {});
		}}
		bind:open={() => true, (v) => v || (editingId = null)}
	/>
{/if}
{#if merging}
	<UserMergeDialog
		users={chosen}
		{roles}
		bind:open={merging}
		onmerged={merged}
		onstale={() => void load()}
	/>
{/if}

<style>
	header {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
	h2 {
		margin: 0;
		font-size: var(--text-md);
		font-weight: 600;
		color: var(--text-3);
	}
	.search {
		position: sticky;
		top: 0;
		z-index: var(--z-sticky);
		margin-block: calc(-1 * var(--space-2));
		padding-block: var(--space-2);
		background: var(--bg);
	}
	.num {
		white-space: nowrap;
		font-size: var(--text-sm);
	}
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
		border-radius: var(--radius-lg);
		overflow: hidden;
	}
	li {
		display: grid;
		grid-template-columns: var(--space-10) minmax(0, 1fr);
		scroll-margin-block: var(--space-12);
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	li:hover {
		background: var(--surface-3);
	}
	li.selected {
		background: var(--accent-soft);
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 4fr) minmax(0, 3fr) minmax(0, 3fr) auto;
		align-items: center;
		gap: var(--space-2);
		box-sizing: border-box;
		min-height: var(--space-10);
		padding: var(--space-2) var(--space-3) var(--space-2) 0;
		border: 0;
		background: none;
		color: var(--text-3);
		font: inherit;
		font-size: var(--text-sm);
		text-align: left;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	.row:focus-visible {
		outline-offset: calc(-1 * var(--space-0-5));
	}
	.name {
		font-size: var(--text-md);
		font-weight: 500;
		color: var(--text);
	}
	.tags {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2);
		text-align: right;
		color: var(--text-2);
	}
	.muted .name,
	.muted .tags {
		color: var(--text-3);
	}
	.selection {
		position: sticky;
		bottom: var(--space-3);
		z-index: var(--z-sticky);
		align-self: center;
		max-width: 100%;
	}
	:global([data-width='xs']) .row {
		grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
		row-gap: 0;
	}
	:global([data-width='xs']) .tags {
		grid-column: 2;
		grid-row: 1 / 3;
		gap: var(--space-1);
	}
	:global([data-width='xs']) .row > :global(svg) {
		display: none;
	}
</style>
