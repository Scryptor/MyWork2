<script lang="ts">
	import Copy from '@lucide/svelte/icons/copy';
	import Download from '@lucide/svelte/icons/download';
	import FileText from '@lucide/svelte/icons/file-text';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { publicPhonePage, desktopHistory } from './archive.js';
	import { serverDetails } from './details.js';
	import { withReadTimeout } from './read-timeout.js';
	import { onMount } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import { downloadText } from '#lib/platform/download.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import {
		onSupportReset,
		primaryProblem,
		type Attempt,
		snapshot,
		reportEntries,
		problems,
		type Snapshot,
		supportReport,
		type SupportPeriod,
		type SupportSection
	} from './journal.js';

	const t = ru.support;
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
	let period = $state<SupportPeriod>('history');
	let report = $state.raw<ReturnType<typeof supportReport> | null>(null);
	let result = $state<
		'download' | 'copied' | 'copyFailed' | 'saveFailed' | 'saved' | 'writeFailed' | null
	>(null);
	let saveDetail = $state('');
	let saving = $state(false);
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
		pinned = !!selection;
		period = range ?? 'history';
		function issueFor(source: Snapshot) {
			if (selection) return primaryProblem(source, selection)?.id;
			const candidates = problems(source, next);
			return (
				candidates.find((e) => e.id === choice)?.id ??
				candidates.find((e) => e.section === section)?.id ??
				candidates[0]?.id
			);
		}
		function render(source: Snapshot, details?: Map<string, string[]>, complete = true) {
			data = source;
			issue = issueFor(source);
			// До загрузки архива отсутствие ошибок в текущем сеансе ничего не говорит о разделе.
			if (complete && period === 'failure' && !selection && !issue) period = 'history';
			report = supportReport(next, period, version, source, issue, details, selection);
		}
		const readArchive = !publicPhonePage() && isTauri();
		render(local, undefined, !readArchive);
		let source = local;
		let privileged = false;
		try {
			if (publicPhonePage()) return;
			if (readArchive) {
				// Не меняем снимок сеанса и не показываем архив других сотрудников,
				// пока сервер собирает подробности и повторно проверяет права.
				source = { ...local, notices: [...local.notices] };
				// Дозагрузка с VPS ограничена 20 секундами. Оставляем время на
				// сверку прав, чтение местных файлов и передачу большого ответа.
				try {
					privileged =
						(await withReadTimeout(signal, 35000, (read) =>
							// Команда Tauri может продолжать работу после отмены ожидания.
							Promise.race([
								desktopHistory(source, read),
								new Promise<never>((_, reject) =>
									read.addEventListener('abort', () => reject(new Error()), { once: true })
								)
							])
						)) ?? true;
				} catch {
					source.notices.push('Архив компьютера недоступен.');
				}
			}
			if (signal.aborted) return;
			const { selected: events } = reportEntries(next, period, source, issueFor(source), selection);
			if (events.some((e) => e.failed && e.requestId)) {
				const { messages, notices, denied } = await serverDetails(events, signal);
				if (signal.aborted) return;
				if (denied && privileged) {
					source = local;
					source.notices.push(
						'Доступ к архиву других сеансов не подтверждён. Показаны события текущего сеанса.'
					);
				}
				source.notices.push(...notices);
				render(source, messages);
			} else if (source !== local) render(source);
		} catch {
			if (!signal.aborted) {
				local.notices.push('Не удалось собрать подробности. Показаны доступные записи.');
				render(local);
			}
		} finally {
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

	async function save() {
		const current = report;
		if (!current || saving) return;
		const attempt = ++action;
		result = null;
		const native = isTauri() && '__MW_SUPPORT_SAVE__' in window;
		try {
			if (!native) {
				downloadText(current.name, current.text);
				result = 'download';
				return;
			}
			saving = true;
			const { invoke } = await import('@tauri-apps/api/core');
			if (report !== current || attempt !== action) return;
			const path = await invoke<string | null>('support_save', {
				name: current.name,
				text: current.text
			});
			if (report !== current || attempt !== action || !path) return;
			saveDetail = path;
			result = 'saved';
		} catch (error) {
			if (report !== current || attempt !== action) return;
			saveDetail = native ? String(error) : '';
			result = native ? 'writeFailed' : 'saveFailed';
		} finally {
			saving = false;
		}
	}
</script>

<Button icon={FileText} onclick={() => show('all', 'history', undefined, attempt)}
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
					bind:value={
						() => selected,
						(value) => show(value ?? selected, period, issue, pinned ? attempt : undefined)
					}
				/>
				<Select
					label={t.period}
					items={periods.filter((item) => item.value !== 'failure' || failures.length || pinned)}
					bind:value={
						() => period,
						(value) => show(selected, value ?? period, issue, pinned ? attempt : undefined)
					}
				/>
			</div>
			{#if period === 'failure' && (failures.length > 1 || (pinned && !issue && failures.length))}
				<Select
					label="Проблема"
					items={failures}
					bind:value={() => issue ?? null, (value) => show(selected, 'failure', value ?? undefined)}
				/>
			{/if}
			<div class="privacy">
				<TriangleAlert size={20} aria-hidden="true" />
				<p>{t.privacy}</p>
			</div>
			{#if busy}<p role="status">Собираем подробности…</p>{/if}
			<textarea bind:this={preview} aria-label={t.content} rows={9} readonly value={report.text}
			></textarea>
			<p class="limits">{t.limits}</p>
			{#if result}
				<div bind:this={feedback}>
					{#if result === 'saved' || result === 'writeFailed'}
						<Callout tone={result === 'saved' ? 'info' : 'warning'} title={t[result]}>
							<p>{saveDetail}</p>
						</Callout>
					{:else if result === 'saveFailed' || result === 'copyFailed'}
						<Callout tone="warning">{t[result]}</Callout>
					{:else}
						<Callout tone="info" title={result === 'copied' ? t.copied : report.name}>
							{#if result === 'download'}<p>{t.download}</p>{/if}
						</Callout>
					{/if}
				</div>
			{/if}
		</div>
	{/if}

	{#snippet footer()}
		<Button disabled={busy} icon={Copy} onclick={copy}>{t.copy}</Button>
		<Button disabled={busy || saving} icon={Download} variant="primary" onclick={save}
			>{t.save}</Button
		>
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
	p {
		margin: 0;
	}
</style>
