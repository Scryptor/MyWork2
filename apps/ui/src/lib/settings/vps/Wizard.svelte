<script lang="ts">
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { onDestroy, untrack } from 'svelte';
	import { formatBytes } from '#lib/format/bytes.js';
	import { ru } from '#lib/i18n/ru.js';
	import type { VpsStatus } from '#lib/platform/vps.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import KeyValue from '#lib/ui/KeyValue.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Server from './Server.svelte';
	import { WizardState } from './wizard.svelte.js';

	let {
		firstRun = false,
		oncancel,
		profile,
		initialIp,
		onconfigured
	}: {
		firstRun?: boolean;
		oncancel: () => void;
		profile?: VpsStatus;
		initialIp?: string;
		onconfigured?: (status: VpsStatus) => void;
	} = $props();
	const t = ru.vps;
	const model = untrack(
		() => new WizardState(firstRun, oncancel, profile, onconfigured, initialIp)
	);
	onDestroy(() => model.dispose());
	const busy = $derived(!!model.busy);
	const proof = $derived(model.proof);
	const report = $derived(model.report);
	const options = [
		{ value: 'password' as const, label: t.password },
		{ value: 'key' as const, label: t.key }
	];
	const action = $derived.by(() => {
		if (report) return firstRun ? t.install : t.transfer;
		if (proof && !model.confirmed) return t.confirm;
		if (proof) return model.error ? t.checkAgain : t.check;
		if (model.method === 'key') return ru.network.check;
		if (profile) return t.checkSsh;
		return t.check;
	});
	const enabled = $derived(
		report ? !firstRun || model.validOwner : proof ? model.canCheck : model.validTarget
	);

	function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy || !enabled) return;
		if (report) void model.install();
		else if (proof) void model.check();
		else void model.probe();
	}
</script>

{#snippet password()}
	<TextInput
		label={t.sshPassword}
		bind:value={model.password}
		type="password"
		autocomplete="off"
		disabled={busy}
		revealable
	/>
{/snippet}

{#if model.status}
	<Server status={model.status} {firstRun} {oncancel} connecting />
{:else}
	<form class="wizard" autocomplete="off" onsubmit={submit} novalidate>
		{#if !proof}
			{#if profile}
				<h2>{profile.stage === 'ready' && profile.remembered ? t.changeSsh : t.loginSsh}</h2>
				<p>{t.changeHint}</p>
			{:else}
				{#if !firstRun}<h2>{t.move}</h2>
					<p>{t.moveHint}</p>{/if}
				<p>{t.hostHint}</p>
			{/if}
			<div class="pair">
				<TextInput
					label={t.ip}
					readonly={!!profile || !!initialIp}
					bind:value={model.ip}
					error={model.ip && !model.validIp ? t.badIp : undefined}
					disabled={busy}
					autocomplete="off"
					placeholder="203.0.113.42"
				/>
				<TextInput
					label={t.login}
					bind:value={model.login}
					error={model.login && !model.validLogin ? t.badLogin : undefined}
					disabled={busy}
					autocomplete="off"
				/>
			</div>
			<div>
				<SegmentedControl
					label={t.method}
					{options}
					disabled={busy}
					bind:value={() => model.method, (value) => model.chooseMethod(value)}
				/>
			</div>
			{#if model.method === 'password'}
				{@render password()}
			{:else}
				<p>{t.keyHint}</p>
			{/if}
			<Disclosure title={t.more} icon={SlidersHorizontal} meta={t.port + ' ' + model.port} inset>
				<TextInput
					label={t.port}
					inputmode="numeric"
					bind:value={model.port}
					error={!model.validPort ? ru.network.badPort : undefined}
					disabled={busy}
				/>
				{#if model.method === 'password' && model.remember}
					<Checkbox
						label={t.managedKey}
						hint={t.managedHint}
						bind:checked={model.managedKey}
						disabled={busy}
					/>
				{/if}
			</Disclosure>
			<Checkbox label={t.remember} bind:checked={model.remember} disabled={busy} />
			{#if !profile}
				<Checkbox label={t.publish} bind:checked={model.publish} disabled={busy} />
				{#if !model.publish}<p>{t.private}</p>{/if}
			{/if}
		{:else}
			<div class="row">
				<h2>{model.login.trim()}@{model.ip.trim()}:{model.port}</h2>
				{#if report}<Badge tone="success">{t.confirmed}</Badge>{/if}
			</div>
			{#if !report}
				{#if !model.confirmed}
					<p>{t.compare}</p>
					<div class="proof">
						<span>{t.fingerprint}</span>
						<strong>{proof.fingerprint}</strong>
					</div>
				{/if}
				{#if proof.known && proof.remembered && !model.needSudo}
					<Checkbox
						bind:checked={() => model.useSaved, (value) => model.chooseSaved(value)}
						label={t.saved}
						disabled={busy}
					/>
				{/if}
				{#if !model.useSaved}
					{#if model.method === 'key'}
						{#if proof.key_only}<Callout tone="info">{t.errors.key_only}</Callout>{/if}
						{#if model.keyFile || model.agentKey}<strong>{model.keyFile || model.agentKey}</strong
							>{/if}
						<div class="row">
							<Button disabled={busy} onclick={() => void model.selectFile()}>{t.selectKey}</Button>
							<Button disabled={busy} onclick={() => void model.listKeys()}>{t.agent}</Button>
						</div>
						{#each model.keys as fingerprint (fingerprint)}
							<Button disabled={busy} onclick={() => model.selectAgentKey(fingerprint)}
								>{fingerprint}</Button
							>
						{/each}
					{:else if !model.needSudo && (model.askPassword || model.error)}
						{@render password()}
					{/if}
				{/if}
				{#if model.needPassphrase}
					<TextInput
						label={t.passphrase}
						type="password"
						autocomplete="off"
						disabled={busy}
						revealable
						bind:value={model.passphrase}
					/>
				{/if}
				{#if model.needSudo}
					<TextInput
						label={t.sudo}
						type="password"
						autocomplete="off"
						disabled={busy}
						revealable
						bind:value={model.sudoPassword}
					/>
				{/if}
			{:else}
				<KeyValue
					items={[
						{ label: t.system, value: report.system },
						{ label: t.free, value: formatBytes(report.free_bytes) },
						...(!firstRun && report.transfer_bytes != null
							? [{ label: t.data, value: formatBytes(report.transfer_bytes) }]
							: [])
					]}
				/>
				{#if model.remember && !report.remembered}
					<Callout tone="warning">{t.errors.store_locked}</Callout>
				{/if}
				<p>{t.changes} {model.publish ? t.publicChanges : t.private}</p>
				{#if firstRun}
					<h2>{t.owner}</h2>
					<TextInput
						label={t.ownerLogin}
						bind:value={model.ownerLogin}
						disabled={busy}
						autocomplete="off"
					/>
					<TextInput
						label={t.ownerPassword}
						bind:value={model.ownerPassword}
						disabled={busy}
						autocomplete="new-password"
						type="password"
						revealable
						hint={t.ownerHint}
						error={model.ownerPassword && !model.validPassword ? t.shortPassword : undefined}
					/>
					<TextInput
						label={t.timezone}
						bind:value={model.timezone}
						disabled={busy}
						error={!model.validZone ? t.badZone : undefined}
					/>
				{:else}
					<Callout tone="warning">{t.pause}</Callout>
				{/if}
			{/if}
		{/if}
		{#if model.error}<Callout tone="danger">{model.error}</Callout>{/if}
		{#if busy}<div class="row" role="status"><Spinner size="sm" />{model.busy}</div>{/if}
		<div class="actions">
			<Button disabled={busy} onclick={() => void model.cancel()}>{ru.common.cancel}</Button>
			{#if proof}
				<Button variant="ghost" disabled={busy} onclick={() => void model.cancel(true)}
					>{t.edit}</Button
				>
			{/if}
			<Button
				type="submit"
				variant="primary"
				icon={proof && !report ? ShieldCheck : undefined}
				disabled={busy || !enabled}>{action}</Button
			>
		</div>
	</form>
{/if}

<style>
	.wizard {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		max-width: var(--sheet-width);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	h2,
	p {
		margin: 0;
	}
	h2 {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	p,
	.proof span {
		color: var(--text-2);
	}
	.pair {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
	}
	:global([data-width='xs']) .pair {
		grid-template-columns: 1fr;
	}
	.row,
	.actions {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.actions {
		justify-content: flex-end;
		padding-top: var(--space-1);
	}
	.proof {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-3);
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}
	.proof strong {
		font-family: var(--font-mono);
		color: var(--accent-text);
		user-select: text;
	}
</style>
