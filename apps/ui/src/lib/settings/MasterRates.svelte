<script lang="ts">
	import { untrack } from 'svelte';
	import History from '@lucide/svelte/icons/history';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Trash from '@lucide/svelte/icons/trash-2';
	import type { MasterRate } from '$api/MasterRate';
	import type { MasterRateChange } from '$api/MasterRateChange';
	import type { MasterRateHistory } from '$api/MasterRateHistory';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { getMasterRates, changeMasterRate } from '#lib/api/master-rates.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatPrecise, localDateTimeValue, parseLocalDateTime } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import DateTimeInput from '#lib/ui/DateTimeInput.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		masterId,
		name,
		disabled = false
	}: { masterId?: number; name?: string; disabled?: boolean } = $props();
	const t = ru.masterRates;
	const personal = $derived(masterId !== undefined);
	const zone = $derived(app.settings.timezone);
	let loadedZone = $state<string>();
	let observedTime = $state('');
	let open = $state(false);
	let history = $state.raw<MasterRateHistory | null>(null);
	let generalRates = $state.raw<MasterRate[]>([]);
	let generalUnavailable = $state(false);
	let error = $state('');
	let loadError = $state('');
	let retrying = $state(false);
	let stale = $state(false);
	let busy = $state(false);
	let revision = $state(0);
	let text = $state('');
	let mode = $state<'now' | 'date'>('now');
	let date = $state<string | null>(null);
	let editing = $state.raw<MasterRate | null>(null);
	let pending = $state.raw<MasterRateChange | null>(null);
	let confirming = $state(false);

	const latest = $derived.by(() => {
		const snapshot = history;
		return snapshot?.rates.findLast((row) => row.effective_at <= snapshot.now);
	});
	const inherits = $derived(personal && latest?.percent == null);
	const invalid = $derived(!/^\d+$/.test(text) || Number(text) > 100);
	const moment = $derived(date && parseLocalDateTime(date));
	const effective = $derived(
		editing?.effective_at ?? (mode === 'date' && moment ? localDateTimeValue(moment) : null)
	);
	const locked = $derived(busy || stale || disabled || confirming);
	const incomplete = $derived(locked || (mode === 'date' && !effective));
	const canSave = $derived(
		!incomplete && !invalid && (!editing || Number(text) !== editing.percent)
	);
	const rateText = (percent: number | null) => (percent === null ? t.general : `${percent} %`);

	function edit(row: MasterRate | null = null) {
		editing = row;
		mode = 'now';
		date = null;
		text = row?.percent?.toString() ?? '';
	}

	function conflict() {
		stale = true;
		retrying = false;
		loadError = '';
		error = t.conflict;
	}

	function retry() {
		if (busy || confirming || retrying) return;
		if (stale || !history || disabled) revision++;
		else retrying = true;
	}

	function resume() {
		if (loadError && !document.hidden && (!personal || open)) retry();
	}

	const clock = () => localDateTimeValue(serverClock.now());
	const startRequest = () => ({ zone, time: clock() });

	async function receive(
		result: MasterRateHistory,
		requested: { zone: string; time: string },
		{
			saved = false,
			signal,
			boundary
		}: { saved?: boolean; signal?: AbortSignal; boundary?: string }
	) {
		// В другой сессии могли поменять зону, сохранив тот же процент.
		// Не сверяем часы заново из-за округления серверного времени до секунды.
		const early = boundary !== undefined && result.now < boundary;
		const syncClock = early || clock().slice(0, 16) !== result.now.slice(0, 16);
		let failure = '';
		const refreshPercent =
			!personal && (saved || app.settings.master_percent !== result.current_percent);
		if (zone === requested.zone && (syncClock || refreshPercent)) {
			try {
				await app.refreshCatalogs({ syncClock });
				if (early && clock() >= boundary) failure = t.clockMismatch;
			} catch {
				failure = saved ? t.refreshFailed : t.loadFailed;
			}
		}
		if (signal?.aborted) return;
		// Перевод часов возможен и между отправкой запроса и получением ответа.
		loadedZone = requested.zone;
		observedTime = requested.time;
		retrying = false;
		loadError = failure;
		history = result;
	}

	async function load(signal: AbortSignal, version?: number, boundary?: string) {
		try {
			const requested = untrack(startRequest);
			const result = await getMasterRates(masterId, signal);
			if (signal.aborted) return;
			// Не подменяем версию под уже начатой правкой.
			if (open && version !== undefined && result.version !== version) {
				conflict();
				return;
			}
			await receive(result, requested, { signal, boundary });
		} catch (reason) {
			if (signal.aborted) return;
			retrying = false;
			loadError = errorReason(reason);
		}
	}

	$effect(() => {
		if (!open && (personal || untrack(() => history && !stale))) return;
		void revision;
		history = null;
		error = '';
		loadError = '';
		retrying = false;
		stale = false;
		edit();
		if (disabled) {
			// В режиме чтения доступна текущая общая ставка, но не её история.
			if (!personal) void app.refreshCatalogs().catch(() => (loadError = t.loadFailed));
			return;
		}
		const controller = new AbortController();
		void load(controller.signal);
		// Для перехода по общей ставке нужны только даты. Личная история
		// сама содержит текущий процент и свою версию для записи.
		if (personal) {
			generalRates = [];
			generalUnavailable = false;
			getMasterRates(undefined, controller.signal)
				.then((result) => {
					if (!controller.signal.aborted) generalRates = result.rates;
				})
				.catch(() => {
					if (!controller.signal.aborted) generalUnavailable = true;
				});
		}
		return () => controller.abort();
	});

	$effect(() => {
		if (disabled || (!open && personal) || busy || stale || confirming || !history) return;
		if (loadError && !retrying) return;
		const snapshot = history;
		const controller = new AbortController();
		if (retrying || loadedZone !== zone) {
			void load(controller.signal, snapshot.version);
			return () => controller.abort();
		}
		if (!snapshot.rates.length && !generalRates.length) return;
		const firstUpcoming = (rates: MasterRate[]) =>
			rates.find((row) => row.effective_at > snapshot.now)?.effective_at;
		const next = [firstUpcoming(snapshot.rates), firstUpcoming(generalRates)].sort()[0];
		// Осенью часы могут пойти назад и в той же зоне. Даже если все ставки
		// уже вступили в силу, последняя снова может стать будущей.
		// Сравниваем два показания одних часов, а не время ответа и время его получения.
		let previous = observedTime;
		const timer = setInterval(() => {
			const now = clock();
			const backward = now < previous;
			previous = now;
			if (!backward && (!next || now < next)) return;
			clearInterval(timer);
			void load(controller.signal, snapshot.version, backward ? undefined : next);
		}, 1000);
		return () => {
			clearInterval(timer);
			controller.abort();
		};
	});
	$effect(() => {
		if (open)
			return submitShortcut(() => {
				if (canSave) prepare(Number(text));
			});
	});

	function prepare(percent: number | null, remove?: MasterRate) {
		if (!history || locked || (!remove && incomplete)) return;
		const at = remove?.effective_at ?? effective;
		const past = !!at && at <= localDateTimeValue(serverClock.now());
		const change: MasterRateChange = {
			version: history.version,
			effective_at: at,
			percent,
			delete: !!remove,
			confirm_past: past
		};
		if (
			remove ||
			percent === null ||
			past ||
			history.rates.some((row) => row.effective_at === at)
		) {
			pending = change;
			confirming = true;
		} else void save(change);
	}

	async function save(change: MasterRateChange) {
		busy = true;
		error = '';
		// Повтор чтения остаётся доступен, подтверждение относилось к прошлой записи.
		if (loadError === t.refreshFailed) loadError = t.loadFailed;
		try {
			const requested = startRequest();
			const result = await changeMasterRate(masterId, change);
			edit();
			await receive(result, requested, { saved: true });
		} catch (reason) {
			if (reason instanceof ApiError && reason.status === 409) {
				conflict();
			} else if (
				reason instanceof ApiError &&
				reason.body?.fields?.some((f) => f.field === 'confirm_past')
			) {
				// Пока шёл запрос, начало действия могло оказаться в прошлом.
				pending = { ...change, confirm_past: true };
				confirming = true;
				return false;
			} else error = errorReason(reason);
		} finally {
			busy = false;
		}
	}

	function describe(change: MasterRateChange) {
		const at = change.effective_at;
		const saved = history?.rates.find((row) => row.effective_at === at);
		const rate = change.delete && saved ? saved.percent : change.percent;
		return [
			t.when(at ? formatPrecise(at) : t.fromNow, rateText(rate)),
			saved && !change.delete ? t.replace : '',
			rate === null && !change.delete ? t.restoreHint : '',
			change.confirm_past ? t.past : ''
		]
			.filter(Boolean)
			.join(' ');
	}
</script>

<svelte:window ononline={resume} />
<svelte:document onvisibilitychange={resume} />

{#if personal}
	<Button icon={History} {disabled} onclick={() => (open = true)}>{t.personal}</Button>
{:else}
	<div class="field">
		<TextInput
			label={ru.settings.masterPercent}
			help={ru.help.general.masterPercent}
			readonly
			{disabled}
			value={String(app.settings.master_percent)}
		/>
		{#if !disabled}<Button icon={History} onclick={() => (open = true)}>{t.history}</Button>{/if}
	</div>
	{#if !open && loadError}
		<Callout tone="danger">{loadError}</Callout>
		<Button onclick={retry} disabled={retrying}>{ru.common.retry}</Button>
	{/if}
{/if}

<Dialog bind:open title={personal ? t.personal : t.general} description={name} dismissible={!busy}>
	<div class="stack">
		{#if loadError || error}
			<Callout tone="danger">{error || loadError}</Callout>
			{#if error && loadError}<p>{loadError}</p>{/if}
			{#if stale || loadError}<div>
					<Button onclick={retry} disabled={busy || retrying}
						>{stale ? t.reload : ru.common.retry}</Button
					>
				</div>{/if}
		{/if}
		{#if history}
			<div class="current" aria-live="polite">
				<div>
					<strong class="num">{t.current(history.current_percent)}</strong>
					{#if history.effective_at}<p>{t.since(formatPrecise(history.effective_at))}</p>{/if}
				</div>
				{#if personal}
					{#if inherits}<Badge tone="accent">{t.inherited}</Badge>{:else}<span
							>{t.generalNow(history.general_percent)}</span
						>{/if}
				{/if}
			</div>

			{#if generalUnavailable}<p>{t.generalUnavailable}</p>{/if}
			<div class="stack form">
				{#if editing}
					<h3>{t.editAt(formatPrecise(editing.effective_at))}</h3>
				{:else}
					<div class="row">
						<h3>{t.newRate}</h3>
						<SegmentedControl
							label={t.start}
							size="sm"
							bind:value={mode}
							disabled={locked}
							options={[
								{ value: 'now', label: t.now },
								{ value: 'date', label: t.scheduled }
							]}
						/>
					</div>
					{#if mode === 'date'}
						<fieldset disabled={locked}>
							<DateTimeInput label={t.date} bind:value={date} />
							<p>{t.local}</p>
						</fieldset>
					{/if}
				{/if}
				<div class="row amount">
					<TextInput
						label={t.percent}
						inputmode="numeric"
						autocomplete="off"
						disabled={locked}
						bind:value={text}
						error={text && invalid ? t.invalid : undefined}
					>
						{#snippet suffix()}%{/snippet}
					</TextInput>
					<p>{t.basis}</p>
				</div>
				<div class="actions">
					<Button variant="primary" {busy} disabled={!canSave} onclick={() => prepare(Number(text))}
						>{t.save}</Button
					>
					{#if personal && (editing ? editing.percent !== null : !inherits || mode === 'date')}
						<Button disabled={incomplete} onclick={() => prepare(null)}>{t.restore}</Button>
					{/if}
					{#if editing}<Button disabled={locked} variant="ghost" onclick={() => edit()}
							>{ru.common.cancel}</Button
						>{/if}
				</div>
			</div>
			{#if !editing}
				<section aria-label={t.history}>
					<h3>{t.history}</h3>
					<ul>
						{#each history.rates.toReversed() as row (row.effective_at)}
							{@const when = formatPrecise(row.effective_at)}
							<li>
								<div>
									<div class="actions">
										<strong class="num">{rateText(row.percent)}</strong>
										{#if row.effective_at > history.now}<Badge tone="info">{t.planned}</Badge>{/if}
									</div>
									<p class="num">{when}</p>
								</div>
								<div class="actions">
									<IconButton
										icon={Pencil}
										label={t.editAt(when)}
										disabled={locked}
										onclick={() => edit(row)}
									/>
									<IconButton
										icon={Trash}
										label={t.deleteAt(when)}
										disabled={locked}
										onclick={() => prepare(null, row)}
									/>
								</div>
							</li>
						{/each}
						<li>
							<span>{t.original}</span><strong
								>{personal ? t.general : rateText(history.initial_percent)}</strong
							>
						</li>
					</ul>
				</section>
			{/if}
		{:else if !error && !loadError}
			<p role="status">{ru.common.loading}</p>
		{/if}
	</div>
</Dialog>
{#if pending}
	<ConfirmDialog
		bind:open={confirming}
		title={pending.delete
			? t.remove
			: pending.percent === null
				? t.restore
				: t.apply(pending.percent)}
		description={describe(pending)}
		confirmLabel={pending.delete ? t.delete : t.confirm}
		tone={pending.delete ? 'danger' : 'primary'}
		onconfirm={() => (pending ? save(pending) : undefined)}
	/>
{/if}

<style>
	.stack {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: minmax(0, 1fr);
	}
	fieldset {
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	.form {
		gap: var(--space-3);
	}
	.field,
	.row,
	.actions,
	.current,
	li {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.field,
	.amount {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: end;
	}
	.amount {
		grid-template-columns: minmax(0, calc(var(--space-4) * 7)) minmax(0, 1fr);
		align-items: center;
	}
	.row,
	.current,
	li {
		justify-content: space-between;
	}
	.current {
		background: var(--surface-2);
		padding: var(--space-3);
		border-radius: var(--radius-md);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.current strong {
		font-size: var(--text-lg);
		color: var(--accent-text);
	}
	h3,
	p,
	ul {
		margin: 0;
	}
	h3 {
		font-size: var(--text-md);
		font-weight: 600;
	}
	p {
		font-size: var(--text-sm);
		color: var(--text-3);
		margin-top: var(--space-1);
	}
	ul {
		list-style: none;
		padding: 0;
	}
	li {
		padding-block: var(--space-2);
		flex-wrap: nowrap;
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	li > .actions {
		flex-wrap: nowrap;
	}
	:global([data-width='xs']) .field {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
