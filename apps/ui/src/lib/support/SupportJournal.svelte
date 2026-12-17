<script lang="ts">
	import Copy from '@lucide/svelte/icons/copy';
	import Download from '@lucide/svelte/icons/download';
	import FileText from '@lucide/svelte/icons/file-text';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { publicPhonePage, desktopHistory } from './archive.js';
	import { serverDetails } from './details.js';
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
		primaryProblem,
		type Attempt,
		snapshot,
		problems,
		type Snapshot,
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
		label,
		attempt
	}: { section?: SupportSection; version?: string; label?: string; attempt?: Attempt } = $props();

	const sections = (Object.keys(t.sections) as SupportSection[]).map((value) => ({
		value,
		label: t.sections[value]
	}));
	const periods = $derived(
		(Object.keys(t.periods) as SupportPeriod[]).map((value) => ({
			value,
			label: value === 'failure' && pinned ? t.attempt : t.periods[value]
		}))
	);

	let selected = $state<SupportSection>('all');
	let period = $state<SupportPeriod>('recent');
	let report = $state.raw<ReturnType<typeof supportReport> | null>(null);
	let result = $state<'download' | 'copied' | 'copyFailed' | 'saveFailed' | null>(null);
	let preview = $state<HTMLTextAreaElement>();
	let feedback = $state<HTMLDivElement>();
	let action = 0;
	let data = $state.raw<Snapshot>();
	let issue = $state<string>();
	let pinned = $state(false);
	let controller: AbortController | undefined;
	let busy = $state(false);
	const failures = $derived(
		data
			? problems(data, selected).map((e) => ({
					value: e.id,
					label: new Date(e.at).toLocaleString('ru-RU') + ' · ' + e.message.slice(0, 100)
				}))
			: []
	);
	onMount(() => {
		const stop = onSupportReset(close);
		return () => {
			stop();
			controller?.abort();
		};
	});

	$effect(() => {
		if (result) feedback?.scrollIntoView?.({ block: 'nearest' });
	});

	function close() {
		controller?.abort();
		data = undefined;
		report = null;
		result = null;
		busy = false;
	}

	async function show(
		next: SupportSection,
		range?: SupportPeriod,
		choice?: string,
		selection?: Attempt
	) {
		controller?.abort();
		const active = new AbortController();
		controller = active;
		const signal = active.signal;
		const local = snapshot();
		selected = next;
		result = null;
		busy = true;
		let timer: ReturnType<typeof setTimeout>;
		const deadline = new Promise<never>((_, reject) => {
			timer = setTimeout(() => reject(new Error()), 4500);
		});
		function render(source: Snapshot) {
			data = { ...source };
			const candidates = problems(source, next);
			pinned = !!selection;
			period = selection ? 'failure' : (range ?? (candidates.length ? 'failure' : 'recent'));
			issue = selection
				? primaryProblem(source, selection)?.id
				: (candidates.find((e) => e.id === choice)?.id ?? candidates[0]?.id);
			report = supportReport(next, period, version, source, issue, undefined, selection);
			return report;
		}
		render(local);
		try {
			if (publicPhonePage()) return;
			if (isTauri()) {
				try {
					await Promise.race([desktopHistory(local, signal), deadline]);
				} catch {
					local.notices.push('Архив компьютера недоступен.');
				}
			}
			if (signal.aborted) return;
			const shown = render(local);
			if (shown.selected.some((e) => e.failed && e.requestId)) {
				const { messages, notices } = await Promise.race([
					serverDetails(shown.selected, signal),
					deadline
				]);
				if (signal.aborted) return;
				local.notices.push(...notices);
				report = supportReport(next, period, version, local, issue, messages, selection);
			}
		} catch {
			if (!signal.aborted) {
				local.notices.push('Время ожидания истекло. Подробности недоступны.');
				render(local);
			}
		} finally {
			clearTimeout(timer!);
			if (!signal.aborted) {
				active.abort();
				busy = false;
			}
		}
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

<Button icon={FileText} onclick={() => show(section, undefined, undefined, attempt)}
	>{label ?? (attempt ? t.attempt : t.title)}</Button
>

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
					bind:value={() => selected, (value) => show(value ?? selected)}
				/>
				<Select
					label={t.period}
					items={periods.filter((item) => item.value !== 'failure' || failures.length || pinned)}
					bind:value={() => period, (value) => show(selected, value ?? period)}
				/>
			</div>
			{#if period === 'failure' && (failures.length > 1 || (pinned && !issue && failures.length))}
				<Select
					label="Проблема"
					items={failures}
					bind:value={() => issue ?? null, (value) => show(selected, 'failure', value ?? undefined)}
				/>
			{/if}
			{#if busy}<p role="status">Собираем подробности…</p>{/if}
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
		<Button disabled={busy} icon={Copy} onclick={copy}>{t.copy}</Button>
		<Button disabled={busy} icon={Download} variant="primary" onclick={save}>{t.save}</Button>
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
