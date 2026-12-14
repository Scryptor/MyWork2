<script lang="ts">
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import Camera from '@lucide/svelte/icons/camera';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import CircleHelp from '@lucide/svelte/icons/circle-help';
	import ClipboardList from '@lucide/svelte/icons/clipboard-list';
	import Clock from '@lucide/svelte/icons/clock';
	import GripHorizontal from '@lucide/svelte/icons/grip-horizontal';
	import ImageOff from '@lucide/svelte/icons/image-off';
	import Scan from '@lucide/svelte/icons/scan';
	import ShieldAlert from '@lucide/svelte/icons/shield-alert';
	import { ru } from '#lib/i18n/ru.js';
	import { recordPhoneRoute, recordSupport, type SupportEvent } from '#lib/support/journal.js';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TicketQr from './TicketQr.svelte';

	let {
		login,
		origin,
		active,
		status,
		seconds,
		warning
	}: {
		login: boolean;
		origin: string | null;
		active: boolean;
		status: string;
		seconds: number;
		warning: boolean;
	} = $props();
	const t = ru.mobile;
	const commonIssues = [
		{ key: 'scanner', icon: Scan },
		{ key: 'loadingPage', icon: Clock },
		{ key: 'browserWarning', icon: ShieldAlert }
	] as const;
	const loginIssues = [
		{ key: 'enterCode', icon: GripHorizontal },
		{ key: 'orders', icon: ClipboardList }
	] as const;
	const photoIssues = [
		{ key: 'noCamera', icon: Camera },
		{ key: 'noPhoto', icon: ImageOff }
	] as const;
	const issues = $derived([...commonIssues, ...(login ? loginIssues : photoIssues)]);
	type Step = (typeof issues)[number]['key'] | 'question' | 'check' | 'checkOpened' | 'checkFailed';
	let step = $state<Step>('question');
	let open = $state(false);
	const checkLink = $derived(origin && origin + (login ? '/pair' : '/capture') + '?check=1');

	function show() {
		step = 'question';
		open = true;
		recordSupport('phoneHelp');
		if (origin) recordPhoneRoute(login, origin);
	}

	const events: Record<Exclude<Step, 'question'>, SupportEvent> = {
		scanner: 'scannerIssue',
		loadingPage: 'pageLoading',
		browserWarning: 'browserWarning',
		enterCode: 'codeIssue',
		orders: 'orderIssue',
		noCamera: 'cameraIssue',
		noPhoto: 'missingPhoto',
		check: 'connectionCheck',
		checkOpened: 'connectionConfirmed',
		checkFailed: 'connectionMissing'
	};

	function go(next: Exclude<Step, 'question'>) {
		step = next;
		recordSupport(events[next]);
	}

	function back() {
		if (step === 'checkOpened' || step === 'checkFailed') step = 'check';
		else if (step === 'check') step = 'loadingPage';
		else step = 'question';
	}
</script>

<Button icon={CircleHelp} variant="ghost" onclick={show}>{t.help}</Button>
<Dialog bind:open title={t[step]}>
	<div class="steps">
		{#if status}
			<div class="status" class:warning>
				<span role="status">{status}</span>
				{#if seconds > 0}<span class="num">{t.left(seconds)}</span>{/if}
			</div>
		{/if}
		{#if step === 'question'}
			<div class="issues">
				{#each issues as issue (issue.key)}
					<Button
						icon={issue.icon}
						iconEnd={ChevronRight}
						variant="ghost"
						onclick={() => go(issue.key)}>{t[issue.key]}</Button
					>
				{/each}
			</div>
		{:else if step === 'scanner'}
			<p>{t.scannerHelp}</p>
		{:else if step === 'loadingPage'}
			<p>{t.wifi}</p>
			{#if origin}
				<p>{t.checkAddress}</p>
				<strong class="address">{origin}</strong>
				<Button icon={Scan} variant="primary" size="lg" onclick={() => go('check')}
					>{t.check}</Button
				>
				<p class="notice">{t.checkOnly}</p>
			{/if}
		{:else if step === 'browserWarning'}
			<Callout tone="warning">{t.stop}</Callout>
			{#if origin}<strong class="address">{origin}</strong>{/if}
			{#if origin?.startsWith('https://')}
				<p>{t.iphone}</p>
				<p>{t.android}</p>
			{/if}
		{:else if step === 'enterCode'}
			<p>{t.digitsHelp}</p>
			<p>{t.oneAttempt}</p>
		{:else if step === 'orders'}
			<p>{t.ordersHelp}</p>
		{:else if step === 'noCamera' || step === 'noPhoto'}
			<p>{step === 'noCamera' ? t.cameraHelp : t.checkPhoto}</p>
			<p class="notice">{t.photoLimit}</p>
		{:else if step === 'check' && checkLink}
			<p>{t.checkPrompt}</p>
			<TicketQr link={checkLink} label={t.checkQr} />
			<span class="address">{checkLink}</span>
			<div class="answers">
				<Button variant="primary" onclick={() => go('checkOpened')}>{t.checkOpened}</Button>
				<Button onclick={() => go('checkFailed')}>{t.checkFailed}</Button>
			</div>
		{:else if step === 'checkOpened'}
			<p>{t.checkResult}</p>
		{:else if step === 'checkFailed'}
			<p>{t.checkMissing}</p>
			<p>{t.saveReport}</p>
		{/if}
		{#if step !== 'question'}
			<div>
				<Button variant="ghost" icon={ArrowLeft} onclick={back}>{ru.common.back}</Button>
			</div>
		{/if}
	</div>
	{#snippet footer()}
		<Button variant="ghost" onclick={() => (open = false)}
			>{active ? t.backQr : t.backConnection}</Button
		>
		<SupportJournal section="phone" />
	{/snippet}
</Dialog>

<style>
	.steps {
		display: grid;
		gap: var(--space-3);
		font-size: var(--text-lg);
	}
	p {
		margin: 0;
		text-wrap: pretty;
	}
	.status,
	.answers {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.status,
	.notice {
		color: var(--text-2);
		font-size: var(--text-md);
	}
	.status.warning {
		color: var(--warning-text);
	}
	.issues {
		display: grid;
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
	}
	.issues :global(.btn) {
		justify-content: start;
		min-height: var(--control-lg);
		height: auto;
		padding-block: var(--space-2);
		font-size: var(--text-lg);
		white-space: normal;
		text-align: left;
	}
	.issues :global(.btn:hover),
	.issues :global(.btn:focus-visible) {
		color: var(--accent-text);
		background: var(--accent-soft);
	}
	.issues :global(.btn + .btn) {
		border-top-color: var(--border);
	}
	.issues :global(.inner) {
		flex: 1;
		gap: var(--space-3);
	}
	.issues :global(.text) {
		flex: 1;
	}
	.address {
		overflow-wrap: anywhere;
		font-family: var(--font-mono);
		font-size: var(--text-md);
	}
	.answers :global(.btn) {
		flex: auto;
	}
</style>
