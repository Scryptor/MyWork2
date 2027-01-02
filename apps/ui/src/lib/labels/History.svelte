<script lang="ts">
	import { onMount } from 'svelte';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { jobMenu } from '#lib/context-menu/work.js';
	import { jobActions } from './job.js';
	import type { LabelJob } from '$api/LabelJob';
	import type { LabelRequest } from '$api/LabelRequest';
	import {
		labelHistory,
		clearLabelHistory,
		repeatLabel,
		cancelLabelJob,
		resumeLabelJob,
		labelQueue
	} from '#lib/api/labels.js';
	import { formatFull } from '#lib/format/date.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import { type Station, active, proof, failure, stage } from './printers.svelte.js';
	let {
		station,
		onrepeat,
		printerId
	}: { station: Station; onrepeat?: (request: LabelRequest) => void; printerId?: number } =
		$props();
	const same = sessionGuard();
	let jobs = $state.raw<LabelJob[]>([]);
	let busy = $state(false),
		loaded = $state(false),
		clear = $state(false),
		error = $state('');
	let removing = $state.raw<LabelJob | null>(null);
	let reason = $state('');
	let live = true;
	let read: AbortController | undefined;
	async function load() {
		if (!live || !same()) return;
		read?.abort();
		const c = (read = new AbortController());
		try {
			const next = printerId
				? await labelQueue({ id: printerId }, c.signal)
				: await labelHistory(c.signal);
			if (c.signal.aborted || !same()) return;
			jobs = next;
			loaded = true;
		} catch (e) {
			if (!c.signal.aborted) error = failure(e);
		} finally {
			if (read === c) read = undefined;
		}
	}
	onMount(() => {
		void load();
		const timer = setInterval(() => {
			if (
				!read &&
				!busy &&
				(printerId || jobs.some(active)) &&
				document.visibilityState === 'visible'
			)
				void load();
		}, 3000);
		return () => {
			live = false;
			clearInterval(timer);
			read?.abort();
		};
	});
	async function action(op: () => Promise<unknown>) {
		if (!live || busy || !same()) return;
		error = '';
		busy = true;
		try {
			await op();
			await load();
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
	async function resume(job: LabelJob) {
		const id = job.id,
			printer = job.printer_id;
		const code = station.list.local.includes(printer)
			? await proof(printer, { kind: 'resume', id })
			: null;
		if (same() && live) await resumeLabelJob({ id, proof: code });
	}
	async function repeat(id: number) {
		const req = await repeatLabel({ id });
		if (same() && live) onrepeat?.(req);
	}
	function remove(job: LabelJob) {
		reason = '';
		removing = job;
	}
	function menu(job: LabelJob) {
		return {
			...jobMenu(job, {
				repeat: onrepeat && (() => action(() => repeat(job.id))),
				resume: () => action(() => resume(job)),
				cancel: () => remove(job),
				busy
			}),
			valid: () =>
				same() &&
				jobs.some((j) => j.id === job.id && j.status === job.status && j.mine === job.mine)
		};
	}
</script>

<section class="lbl-flow">
	<div class="lbl-row lbl-between">
		<h2>{printerId ? 'Очередь принтера' : 'Мои задания'}</h2>
		<div class="lbl-row">
			<Button
				size="sm"
				disabled={busy}
				onclick={() => {
					error = '';
					void load();
				}}>Обновить</Button
			>
			{#if !printerId && jobs.some((j) => !active(j) && j.status !== 'blocked')}<Button
					variant="ghost"
					size="sm"
					disabled={busy}
					onclick={() => (clear = true)}>Очистить историю</Button
				>{/if}
		</div>
	</div>
	{#if error}<Callout tone="warning">{error}</Callout>{/if}
	{#if loaded && !jobs.length}<div class="lbl-muted">
			{printerId
				? 'Очередь пуста'
				: 'После первой отправки здесь появится результат. Повтор открывает предпросмотр одной копии.'}
		</div>{/if}
	<div>
		{#each jobs as job (job.id)}
			{@const allow = jobActions(job)}
			{@const hasAction = allow.resume || allow.cancel || (onrepeat && allow.repeat)}
			<!-- svelte-ignore a11y_no_noninteractive_tabindex (Shift+F10 в строке без кнопок) -->
			<div class="lbl-line lbl-row" tabindex={hasAction ? -1 : 0} use:rowMenu={() => menu(job)}>
				<div class="lbl-fill">
					<strong data-menu-column="printer">№ {job.id} · {job.printer_name}</strong>
					<div class="lbl-muted">{formatFull(job.created_at)} · {job.author_name}</div>
				</div>
				<div class="lbl-fill">
					<span
						data-menu-column="status"
						class:lbl-error={['unknown', 'blocked'].includes(job.status)}>{stage(job)}</span
					>
					· {job.count}
					шт.
					{#if job.reason && job.status !== 'unknown' && job.status !== 'complete'}<div
							class="lbl-muted"
						>
							{job.reason}
						</div>{/if}
				</div>
				<div class="lbl-row">
					{#if allow.resume}<Button
							size="sm"
							disabled={busy}
							onclick={() => void action(() => resume(job))}>Продолжить</Button
						>{/if}
					{#if allow.cancel}
						<Button size="sm" disabled={busy} onclick={() => remove(job)}>Снять с печати</Button>
					{:else if onrepeat && allow.repeat}
						<Button disabled={busy} size="sm" onclick={() => void action(() => repeat(job.id))}
							>Повторить</Button
						>
					{/if}
				</div>
			</div>
		{/each}
	</div>
</section>
<ConfirmDialog
	bind:open={clear}
	title="Очистить свою историю?"
	description="Завершённые задания исчезнут из истории. Ожидающие задания останутся в очереди."
	confirmLabel="Очистить"
	onconfirm={() => action(clearLabelHistory)}
/>
{#if removing}
	{@const item = removing}
	<ConfirmDialog
		bind:open={
			() => !!removing,
			(v) => {
				if (!v) removing = null;
			}
		}
		title={'Снять задание № ' + item.id + '?'}
		description={item.mine
			? 'Отправить его снова можно из истории.'
			: 'Автор увидит причину снятия задания в истории.'}
		confirmLabel="Снять"
		onconfirm={async () => {
			if (!item.mine && !reason.trim()) return false;
			await action(() => cancelLabelJob({ id: item.id, reason }));
			return true;
		}}
	>
		{#snippet details()}
			{#if !item.mine}<TextInput
					label="Причина снятия"
					maxlength={160}
					bind:value={reason}
					required
				/>{/if}
		{/snippet}
	</ConfirmDialog>
{/if}
