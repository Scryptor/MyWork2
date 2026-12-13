<script lang="ts">
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { untrack } from 'svelte';
	import type { Role } from '$api/Role';
	import type { User } from '$api/User';
	import { ApiError } from '#lib/api/client.js';
	import { mergeUsers } from '#lib/api/users.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { signInLine, userFailure, userFieldErrors, userTitle } from './users.js';

	let {
		open = $bindable(false),
		users,
		roles,
		onmerged,
		onstale
	}: {
		open: boolean;
		users: readonly User[];
		roles: readonly Role[];
		onmerged: (u: User) => void;
		onstale: () => void;
	} = $props();

	const t = ru.users;
	const uid = $props.id();
	const own = $derived(users.find((u) => u.id === app.me.user_id));
	const needsPassword = $derived(users.some((u) => u.has_password));
	const master = $derived(users.some((u) => u.is_master));
	const availableRoles = $derived(roles.filter((r) => users.some((u) => u.role_id === r.id)));
	const needsRole = $derived(availableRoles.length > 1);
	let roleId = $state<number | null>(null);
	let roleError = $state<string>();
	const role = $derived(availableRoles.find((r) => r.id === roleId));
	// В первую очередь предлагаем оставить собственную запись либо ту, с которой уже можно войти.
	let targetId = $state(
		untrack(
			() =>
				(
					own ??
					users.find((u) => u.active && u.can_sign_in && u.has_password) ??
					users.find((u) => u.active) ??
					users[0]
				)?.id
		)
	);
	const target = $derived(users.find((u) => u.id === targetId));
	let password = $state('');
	let passwordError = $state<string>();
	let failure = $state('');
	let busy = $state(false);

	$effect(() => {
		if (open) return submitShortcut(() => void submit());
	});

	async function submit() {
		if (busy || !target || users.length < 2) return;
		failure = '';
		roleError = needsRole && !role ? t.chooseRole : undefined;
		passwordError = needsPassword && !password ? t.passwordRequired : undefined;
		if (roleError || passwordError) return;
		busy = true;
		try {
			const user = await mergeUsers({
				target_id: target.id,
				target_version: target.version,
				sources: users.filter((u) => u.id !== targetId).map(({ id, version }) => ({ id, version })),
				...(needsRole && role ? { role: { id: role.id, version: role.version } } : {}),
				...(needsPassword ? { password } : {})
			});
			open = false;
			onmerged(user);
		} catch (e) {
			// Пароль могли задать отдельно, без изменения версии записи.
			const errors = userFieldErrors(e);
			if (
				(e instanceof ApiError && (e.status === 409 || e.status === 404)) ||
				(!needsPassword && errors.password) ||
				(!needsRole && errors.role)
			) {
				open = false;
				toast.show({ message: t.mergeStale, tone: 'danger' });
				onstale();
				return;
			}
			roleError = needsRole ? errors.role : undefined;
			passwordError = needsPassword ? errors.password : undefined;
			if (!passwordError && !roleError) failure = userFailure(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title={t.mergeTitle} description={t.mergeHint} dismissible={!busy}>
	<form
		id={uid}
		onsubmit={(e) => {
			e.preventDefault();
			void submit();
		}}
	>
		<fieldset disabled={busy}>
			<legend>{t.chooseTarget}</legend>
			<div class="choices">
				{#each users as u (u.id)}
					<label class:chosen={u.id === targetId}>
						<input type="radio" name="target" value={u.id} bind:group={targetId} />
						<span class="record">
							<span class="name">
								{userTitle(u)}
								{#if u === own}<Badge>{t.you}</Badge>{/if}
							</span>
							<span class="detail">
								{availableRoles.find((r) => r.id === u.role_id)?.name} · {signInLine(u)}
							</span>
						</span>
						<span class="number">№ {u.id}</span>
					</label>
				{/each}
			</div>
		</fieldset>
		{#if needsRole}
			<div>
				<Select
					label={t.role}
					required
					disabled={busy}
					items={availableRoles.map((r) => ({ value: r.id, label: r.name }))}
					hint={!role ? t.mergeRole : undefined}
					error={roleError}
					bind:value={
						() => roleId,
						(value) => {
							roleId = value;
							roleError = undefined;
						}
					}
				/>
				{#if role}
					<Disclosure
						title={ru.roles.permissions}
						icon={ShieldCheck}
						inset
						meta={String(role.permissions.length)}
					>
						{#if role.permissions.length}
							<ul>
								{#each role.permissions as permission (permission)}
									<li>{ru.permissions[permission].label}</li>
								{/each}
							</ul>
						{:else}
							<span class="detail">{t.noPermissions}</span>
						{/if}
					</Disclosure>
				{/if}
			</div>
		{/if}
		{#if needsPassword}
			<TextInput
				label={t.newPassword}
				type="password"
				revealable
				autocomplete="new-password"
				required
				disabled={busy}
				hint={t.mergePassword}
				error={passwordError}
				bind:value={password}
			/>
		{/if}
		<Callout tone="warning">
			{t.mergeWarning}
			{#if master}{t.mergeMaster}{/if}
			{#if needsPassword && (!target?.active || !target.can_sign_in)}
				<strong>{t.mergeNoSignIn}</strong>
			{/if}
			{#if own}<strong>{t.mergeSignOut}</strong>{/if}
		</Callout>
		{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
	</form>
	{#snippet footer()}
		<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button variant="primary" type="submit" form={uid} disabled={!target} {busy}
			>{ru.merge.action}</Button
		>
	{/snippet}
</Dialog>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	fieldset {
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	legend {
		padding: 0 0 var(--space-2);
		font-weight: 600;
	}
	.choices {
		max-height: var(--popup-max-height);
		overflow-y: auto;
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
	}
	label {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-3);
		cursor: pointer;
	}
	label + label {
		border-top: 1px solid var(--border);
	}
	label:hover {
		background: var(--surface-3);
	}
	.chosen {
		background: var(--accent-soft);
	}
	input {
		margin: 0;
		width: var(--space-4);
		height: var(--space-4);
		flex: none;
		accent-color: var(--accent);
		cursor: inherit;
	}
	.record {
		display: flex;
		flex-direction: column;
		flex: 1;
		overflow-wrap: anywhere;
	}
	.name {
		font-weight: 500;
	}
	.detail,
	.number {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.number {
		font-variant-numeric: tabular-nums;
	}
	ul {
		margin: 0;
		padding-left: var(--space-6);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	strong {
		display: block;
		margin-top: var(--space-1);
		font-weight: 600;
	}
</style>
