<script lang="ts">
	import Copy from '@lucide/svelte/icons/copy';
	import Download from '@lucide/svelte/icons/download';
	import FileText from '@lucide/svelte/icons/file-text';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { onMount } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import { downloadText } from '#lib/platform/download.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { creatorTelegram, creatorVk } from './contacts.js';
	import {
		onSupportReset,
		supportReport,
		type SupportPeriod,
		type SupportSection
	} from './journal.js';

	const t = ru.support;
	// В программе обычный переход на внешний сайт открывает системный браузер.
	const target = isTauri() ? undefined : '_blank';
	let {
		section = 'all',
		version,
		label = t.title
	}: { section?: SupportSection; version?: string; label?: string } = $props();

	const sections = (Object.keys(t.sections) as SupportSection[]).map((value) => ({
		value,
		label: t.sections[value]
	}));
	const periods = (Object.keys(t.periods) as SupportPeriod[]).map((value) => ({
		value,
		label: t.periods[value]
	}));

	let selected = $state<SupportSection>('all');
	let period = $state<SupportPeriod>('recent');
	let report = $state.raw<ReturnType<typeof supportReport> | null>(null);
	let result = $state<'download' | 'copied' | 'copyFailed' | 'saveFailed' | null>(null);
	let preview = $state<HTMLTextAreaElement>();
	let feedback = $state<HTMLDivElement>();
	let action = 0;
	onMount(() => onSupportReset(close));

	$effect(() => {
		if (result) feedback?.scrollIntoView?.({ block: 'nearest' });
	});

	function close() {
		report = null;
		result = null;
	}

	function show(next: SupportSection, range: SupportPeriod) {
		selected = next;
		period = range;
		report = supportReport(next, range, version);
		result = null;
	}

	async function copy() {
		const current = report;
		if (!current) return;
		const attempt = ++action;
		try {
			await navigator.clipboard.writeText(current.text);
			if (report === current && attempt === action) result = 'copied';
		} catch {
			if (report !== current || attempt !== action) return;
			preview?.focus();
			preview?.select();
			result = 'copyFailed';
		}
	}

	function save() {
		if (!report) return;
		action++;
		try {
			downloadText(report.name, report.text);
			result = 'download';
		} catch {
			result = 'saveFailed';
		}
	}
</script>

<Button icon={FileText} onclick={() => show(section, 'recent')}>{label}</Button>

<Dialog
	bind:open={
		() => report !== null,
		(open) => {
			if (!open) close();
		}
	}
	title={t.title}
	size="lg"
>
	{#if report}
		<div class="journal">
			<div class="filters">
				<Select
					label={t.section}
					items={sections}
					bind:value={() => selected, (value) => show(value ?? selected, period)}
				/>
				<Select
					label={t.period}
					items={periods}
					bind:value={() => period, (value) => show(selected, value ?? period)}
				/>
			</div>
			<textarea bind:this={preview} aria-label={t.content} rows={9} readonly value={report.text}
			></textarea>
			<p class="limits">{t.limits}</p>
			<div class="privacy">
				<ShieldCheck size={20} aria-hidden="true" />
				<p>{t.privacy}</p>
			</div>
			{#if result}
				<div bind:this={feedback}>
					{#if result === 'saveFailed' || result === 'copyFailed'}
						<Callout tone="warning">{t[result]}</Callout>
					{:else}
						<Callout tone="info" title={result === 'copied' ? t.copied : report.name}>
							{#if result === 'download'}<p>{t.download}</p>{/if}
							<h3>{t.send}</h3>
							<ol>
								<li>
									{t.chat} —
									<a href={creatorTelegram} {target} rel="external noopener noreferrer"
										>{ru.settings.creatorTelegram}</a
									>
									{t.or}
									<a href={creatorVk} {target} rel="external noopener noreferrer"
										>{ru.settings.creatorVk}</a
									>.
								</li>
								<li>{result === 'download' ? t.attach : t.paste}</li>
							</ol>
						</Callout>
					{/if}
				</div>
			{/if}
		</div>
	{/if}

	{#snippet footer()}
		<Button icon={Copy} onclick={copy}>{t.copy}</Button>
		<Button icon={Download} variant="primary" onclick={save}>{t.save}</Button>
	{/snippet}
</Dialog>

<style>
	.journal {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.filters {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
	}
	:global([data-width='xs']) .filters {
		grid-template-columns: minmax(0, 1fr);
	}
	textarea {
		box-sizing: border-box;
		width: 100%;
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
		color: var(--text);
		font: var(--text-sm) / var(--leading-normal) var(--font-mono);
		resize: vertical;
	}
	.limits {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.privacy {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-2);
	}
	.privacy :global(svg) {
		flex: none;
		color: var(--accent-text);
	}
	p,
	ol {
		margin: 0;
	}
	h3 {
		margin: var(--space-2) 0 var(--space-1);
		font-size: var(--text-md);
	}
	ol {
		padding-left: var(--space-4);
	}
	a {
		color: inherit;
	}
</style>
