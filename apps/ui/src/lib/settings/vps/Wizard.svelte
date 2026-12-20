<script lang="ts">
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { onDestroy, untrack } from 'svelte';
	import { formatBytes } from '#lib/format/bytes.js';
	import { ru } from '#lib/i18n/ru.js';
	import { vpsSteps as steps } from '#lib/i18n/vps-steps.js';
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
	import WizardStep from '#lib/ui/WizardStep.svelte';
	import Server from './Server.svelte';
	import Facts from './Facts.svelte';
	import AddressChoice from './AddressChoice.svelte';
	import { problemText } from './errors.js';
	import { WizardState } from './wizard.svelte.js';

	let {
		firstRun = false,
		oncancel,
		profile,
		initialIp,
		ondenied,
		ontrustlost,
		onconfigured
	}: {
		firstRun?: boolean;
		oncancel: () => void;
		profile?: VpsStatus;
		initialIp?: string;
		ondenied?: () => void;
		ontrustlost?: (problem: string, attempt?: string) => void;
		onconfigured?: (status: VpsStatus) => void;
	} = $props();
	const t = ru.vps;
	const model = untrack(
		() =>
			new WizardState(firstRun, oncancel, profile, onconfigured, initialIp, ondenied, ontrustlost)
	);
	onDestroy(() => model.dispose());
	const busy = $derived(!!model.busy);
	const proof = $derived(model.proof);
	const report = $derived(model.report);
	const fixedIp = $derived(!!profile || !!initialIp);
	let addressAccepted = $state(false);
	const address = $derived(!fixedIp && !addressAccepted);
	const accessStep = $derived(fixedIp ? 1 : 2);
	const total = $derived(accessStep + (profile ? 1 : 2));
	const current = $derived.by(() => {
		if (address) return { step: 1, title: steps.address, hint: steps.host };
		if (report && !model.ready) return { step: total, title: t.inspect, hint: undefined };
		if (report)
			return firstRun
				? { step: total, title: t.owner, hint: steps.owner }
				: { step: total, title: steps.transfer, hint: steps.backup };
		if (proof)
			return model.confirmed
				? { step: accessStep + 1, title: steps.check, hint: steps.checked }
				: { step: accessStep + 1, title: steps.verify, hint: steps.fingerprint };
		if (profile)
			return {
				step: accessStep,
				title: profile.stage === 'ready' && profile.remembered ? t.changeSsh : t.loginSsh,
				hint: t.changeHint
			};
		return { step: accessStep, title: steps.access, hint: steps.ssh };
	});
	const options = [
		{ value: 'password' as const, label: t.password },
		{ value: 'key' as const, label: t.key }
	];
	const action = $derived.by(() => {
		if (address) return steps.next;
		if (report && !model.ready) return t.afterFix;
		if (report)
			return firstRun
				? report.inspection?.services?.length || report.inspection?.running
					? t.alongside
					: t.install
				: t.transfer;
		if (proof && !model.confirmed) return t.confirm;
		if (proof) return model.error ? t.checkAgain : t.check;
		if (model.method === 'key') return ru.network.check;
		if (profile) return t.checkSsh;
		return t.check;
	});
	const enabled = $derived.by(() => {
		if (address) return model.validIp;
		if (report) return !model.ready || model.canInstall;
		return proof ? model.canCheck : model.validTarget;
	});

	async function edit() {
		await model.cancel(true);
		if (!model.proof) addressAccepted = false;
	}

	function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy || !enabled) return;
		if (address) addressAccepted = true;
		else if (report && !model.ready) model.retryCheck();
		else if (report) void model.install();
		else if (proof) void model.check();
		else void model.probe();
	}
</script>

{#snippet password()}
	<TextInput
		label={t.sshPassword}
		bind:value={model.password}
		hint={!proof ? steps.password : undefined}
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
		<WizardStep
			{...current}
			{total}
			{busy}
			onback={!fixedIp && !address && !proof ? edit : undefined}
		>
			{#if address}
				{#if !firstRun}<p>{t.moveHint}</p>{/if}
				<TextInput
					label={t.ip}
					bind:value={model.ip}
					error={model.ip && !model.validIp ? t.badIp : undefined}
					hint={steps.ip}
					disabled={busy}
					autocomplete="off"
					placeholder="203.0.113.42"
				/>
			{:else if !proof}
				<div class="pair">
					<TextInput
						label={t.ip}
						readonly
						bind:value={model.ip}
						error={model.ip && !model.validIp ? t.badIp : undefined}
						disabled={busy}
						autocomplete="off"
						placeholder="203.0.113.42"
					/>
					<TextInput
						label={t.login}
						hint={steps.login}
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
						hint={steps.port}
						inputmode="numeric"
						bind:value={model.port}
						error={!model.validPort ? ru.network.badPort : undefined}
						disabled={busy}
					/>
					{#if model.method === 'password' && model.remember}
						<Checkbox
							label={t.managedKey}
							hint={t.managedHint}
							bind:checked={() => model.managedKey, (value) => model.chooseManagedKey(value)}
							disabled={busy}
						/>
						{#if model.managedKey}
							<Checkbox
								label={t.rememberSudo}
								hint={t.managedSudoHint}
								bind:checked={model.rememberSudo}
								disabled={busy}
							/>
						{/if}
					{/if}
				</Disclosure>
				<Checkbox
					label={t.remember}
					hint={steps.remember}
					bind:checked={() => model.remember, (value) => model.chooseRemember(value)}
					disabled={busy}
				/>
			{:else}
				<div class="row">
					<strong>{model.login.trim()}@{model.ip.trim()}:{model.port}</strong>
					{#if model.ready}<Badge tone="success">{t.confirmed}</Badge>{/if}
				</div>
				{#if !report}
					{#if !model.confirmed}
						{#if proof.previous_fingerprint}
							<Callout tone="danger">{t.changedKey}</Callout>
							<div class="proof">
								<span>{t.previousFingerprint}</span>
								<strong>{proof.previous_fingerprint}</strong>
							</div>
						{/if}
						<div class="proof">
							<span>{t.fingerprint}</span>
							<strong>{proof.fingerprint}</strong>
						</div>
						{#if proof.previous_fingerprint}
							<Checkbox
								label={t.checkedNewKey}
								bind:checked={model.newKeyChecked}
								disabled={busy}
							/>
						{:else}
							<p>{steps.mismatch}</p>
						{/if}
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
							{#if !model.keyFile && !model.agentKey}<p>{steps.key}</p>{/if}
							{#if model.keyFile || model.agentKey}<strong>{model.keyFile || model.agentKey}</strong
								>{/if}
							<div class="row">
								<Button disabled={busy} onclick={() => void model.selectFile()}
									>{t.selectKey}</Button
								>
								<Button disabled={busy} onclick={() => void model.listKeys()}>{t.agent}</Button>
							</div>
							{#each model.keys as fingerprint (fingerprint)}
								<Button disabled={busy} onclick={() => model.selectAgentKey(fingerprint)}
									>{fingerprint}</Button
								>
							{/each}
						{:else if model.askPassword || (!model.needSudo && model.error)}
							{@render password()}
						{/if}
					{/if}
					{#if model.needPassphrase}
						<TextInput
							label={t.passphrase}
							hint={steps.passphrase}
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
							hint={steps.sudo}
							type="password"
							autocomplete="off"
							disabled={busy}
							revealable
							bind:value={model.sudoPassword}
						/>
						{#if model.remember}
							<Checkbox
								label={t.rememberSudo}
								hint={t.rememberSudoHint}
								bind:checked={model.rememberSudo}
								disabled={busy}
							/>
						{/if}
					{/if}
				{:else if !model.ready}
					<Callout tone="danger"
						>{problemText(report, false, profile?.verify_staging) || t.unknown}</Callout
					>
					<Facts result={report} />
				{:else}
					<Facts result={report} />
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
					{:else if !profile && model.remember && report.remembered}
						<p>{t.rememberOnInstall}</p>
					{/if}
					{#if !report.remembered}<p>{t.nextSsh}</p>{/if}
					{#if report.return_issue}<Callout tone="warning"
							>{t.returnIssues[report.return_issue]}</Callout
						>{/if}
					{#if model.needsDocker}
						{#if model.docker}<p>{t.dockerAccepted}</p>
						{:else}<p>{t.dockerHint}</p>
							<div>
								<Button disabled={busy} onclick={() => (model.docker = true)}>{t.docker}</Button>
							</div>{/if}
					{/if}
					{#if model.choice}
						<AddressChoice
							choice={model.choice}
							ufw={report.inspection!.ufw}
							{busy}
							onnote={(message) => model.note(message)}
						/>
						<div>
							<Button disabled={busy} onclick={() => model.leaveHttps()}>{t.leaveSsh}</Button>
						</div>
					{:else}
						<div class="row">
							<strong>{t.sshOnly}</strong>
							{#if model.offer}<Button disabled={busy} onclick={() => model.chooseHttps()}
									>{t.selectPort(report.inspection!.https_port!)}</Button
								>{/if}
						</div>
					{/if}
					<p>{t.changes} {model.choice ? t.publicChanges : t.private}</p>
					{#if firstRun}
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
							hint={steps.timezone}
							bind:value={model.timezone}
							disabled={busy}
							error={!model.validZone ? t.badZone : undefined}
						/>
					{:else}
						<Callout tone="warning">{t.pause}</Callout>
					{/if}
				{/if}
			{/if}
			{#if model.error}<Callout tone="danger">{model.error}</Callout><SupportJournal
					section="vps"
					attempt={model.attempt ? { operation: model.attempt } : undefined}
				/>{/if}
			{#if busy}<div class="row" role="status"><Spinner size="sm" />{model.busy}</div>{/if}
			{#snippet actions()}
				<Button disabled={busy} onclick={() => void model.cancel()}>{ru.common.cancel}</Button>
				{#if proof}
					<Button variant="ghost" disabled={busy} onclick={edit}>{t.edit}</Button>
				{/if}
				<Button
					type="submit"
					variant="primary"
					icon={proof && !report ? ShieldCheck : undefined}
					disabled={busy || !enabled}>{action}</Button
				>
			{/snippet}
		</WizardStep>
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
	p {
		margin: 0;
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
	.wizard :global(button.btn) {
		max-width: 100%;
		height: auto;
		min-height: var(--control-md);
		white-space: normal;
	}
	.row {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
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
