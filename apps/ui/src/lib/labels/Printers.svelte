<script lang="ts">
	import { onMount } from 'svelte';
	import Plus from '@lucide/svelte/icons/plus';
	import type { LabelPrinter } from '$api/LabelPrinter';
	import type { LabelCatalog } from '$api/LabelCatalog';
	import type { LabelRoll } from '$api/LabelRoll';
	import {
		deleteLabelPrinter,
		deleteLabelRoll,
		labelRolls,
		revokeLabelExecutor
	} from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import { type Station, nameOf, printerStatus, failure, versionOf } from './printers.svelte.js';
	import { rollDetails } from './rolls.js';
	import PrinterEdit from './PrinterEdit.svelte';
	import Profile from './Profile.svelte';
	import Connect from './Connect.svelte';
	import Service from './Service.svelte';
	import History from './History.svelte';
	let {
		station,
		catalog,
		manage,
		onchanged,
		onprobe
	}: {
		station: Station;
		catalog: LabelCatalog;
		manage: boolean;
		onchanged: () => void;
		onprobe: (p: LabelPrinter) => void;
	} = $props();
	const same = sessionGuard();
	const desktop = isTauri();
	let rolls = $state.raw<LabelRoll[]>([]);
	let editing = $state.raw<LabelPrinter | null | undefined>(undefined),
		roll = $state.raw<LabelRoll | null | undefined>(undefined);
	let expanded = $state<number | null>(null),
		error = $state('');
	let pairIssue = $state.raw<{ id: number; message: string }>();
	let confirmation = $state.raw<{
		title: string;
		description: string;
		run: () => Promise<unknown>;
	} | null>(null);
	function lastSeen(age: number) {
		if (age < 60) return 'Связь ' + age + ' с назад';
		if (age < 3600) return 'Связь ' + Math.floor(age / 60) + ' мин назад';
		if (age < 86400) return 'Связь ' + Math.floor(age / 3600) + ' ч назад';
		return 'Связь ' + Math.floor(age / 86400) + ' дн. назад';
	}
	const profiles = $derived([...catalog.profiles, ...rolls.map((r) => r.profile)]);
	async function readRolls() {
		try {
			rolls = await labelRolls();
		} catch (e) {
			error = failure(e);
		}
	}
	onMount(() => {
		void readRolls();
	});
	async function refresh() {
		if (same()) await station.refresh();
	}
	async function saved(p: LabelPrinter, issue?: string) {
		pairIssue = issue ? { id: p.id, message: issue } : undefined;
		editing = undefined;
		expanded = p.id;
		await refresh();
	}
	function closeProfile() {
		roll = undefined;
		void readRolls();
		onchanged();
	}
	async function apply() {
		if (!confirmation || !same()) return;
		error = '';
		try {
			await confirmation.run();
			if (same()) {
				await refresh();
				await readRolls();
				onchanged();
			}
		} catch (e) {
			error = failure(e);
		}
	}
</script>

<div class="lbl-flow">
	<div class="lbl-row lbl-between">
		<h2>Принтеры этикеток</h2>
		<div class="lbl-row">
			<Button size="sm" onclick={() => void refresh()}>Обновить</Button>
			{#if manage && editing === undefined}
				<Button
					icon={Plus}
					variant="primary"
					onclick={() => {
						expanded = null;
						editing = null;
					}}>Добавить принтер</Button
				>
			{/if}
		</div>
	</div>
	{#if error || station.error}<Callout tone="danger">{error || station.error}</Callout>{/if}
	{#if manage && !desktop}<Callout tone="info"
			>В браузере можно печатать на общих принтерах. Для подключения откройте «Этикетки → Принтеры»
			в настольной программе на компьютере с принтером.</Callout
		>{/if}
	{#if manage && editing !== undefined}
		{#key editing?.id}
			<PrinterEdit
				printer={editing}
				{profiles}
				onsaved={(p, issue) => void saved(p, issue)}
				oncancel={() => (editing = undefined)}
			/>{/key}
	{/if}
	{#each station.list.all as p (p.id)}
		{@const local = station.list.local.includes(p.id)}
		<div class="lbl-line lbl-flow">
			<div class="lbl-row">
				<div class="lbl-fill">
					<strong>{nameOf(p)}</strong>
					<div class="lbl-muted">
						{#if p.system}
							{rollDetails(p.profile, true)}
						{:else}
							{rollDetails(p.profile)} · {p.profile.dpi} dpi · {p.profile.mode === 'T'
								? 'С риббоном'
								: 'Термобумага'}
						{/if}
					</div>
				</div>
				<div class="lbl-fill">
					{#if p.online && !p.pending && !p.paused && p.status === 'Готов'}
						<Badge tone="success">{printerStatus(p)}</Badge>
						{#if p.system}
							<div class="lbl-muted">
								Компьютер видит принтер в списке, даже если устройство выключено.
							</div>
						{/if}
					{:else}
						<Badge tone="warning"
							>{p.paused
								? 'Проверьте ленту'
								: !p.paired
									? 'Не подключён'
									: p.pending
										? 'Настройте рулон'
										: !p.online
											? 'Нет связи'
											: 'Проверьте принтер'}</Badge
						>
						<div class="lbl-muted">{p.status}</div>
					{/if}
					<div class="lbl-muted">
						{p.shared ? 'Общий доступ' : 'Без общего доступа'}{local ? ' · На этом компьютере' : ''}
					</div>
					{#if p.last_seen_seconds != null}<div class="lbl-muted">
							{lastSeen(p.last_seen_seconds)}
						</div>{/if}
				</div>
				{#if local || p.shared}
					<Button
						size="sm"
						disabled={station.id === p.id && !station.stale}
						onclick={() => station.choose(p.id)}
						>{station.id === p.id && !station.stale ? 'Выбран' : 'Выбрать'}</Button
					>
				{/if}
				{#if manage && editing !== null}<Button
						size="sm"
						onclick={() => (expanded = expanded === p.id ? null : p.id)}
						>{expanded === p.id ? 'Свернуть' : 'Управление'}</Button
					>{/if}
			</div>
			{#if expanded === p.id && manage}
				<div class="lbl-row">
					<Button size="sm" onclick={() => (editing = p)}>Имя и общий доступ</Button>
					{#if p.paired}
						<Button
							size="sm"
							onclick={() =>
								(confirmation = {
									title: 'Отозвать подключение?',
									description:
										'Компьютер перестанет получать задания. Ожидающие задания будут сняты.',
									run: () => revokeLabelExecutor(versionOf(p))
								})}>Отозвать привязку</Button
						>
					{/if}
					<Button
						size="sm"
						variant="ghost"
						onclick={() =>
							(confirmation = {
								title: 'Удалить «' + p.name + '»?',
								description:
									'MyWork отключит принтер и снимет ожидающие задания. История сохранится.',
								run: () => deleteLabelPrinter(versionOf(p))
							})}>Удалить принтер</Button
					>
				</div>
				{#if p.emulator}<div class="lbl-muted">
						Эмулятор проверяет протокол без передачи данных оборудованию.
					</div>{/if}
				{#if !p.paired && desktop}
					{#if pairIssue?.id === p.id}
						<Callout tone="danger" title="Принтер сохранён. Подключение не завершено.">
							{pairIssue.message} Повторите подключение ниже. Добавлять принтер заново не нужно.
						</Callout>
					{/if}
					{#key p.version}
						<Connect
							printer={p}
							ondone={() => {
								pairIssue = undefined;
								void refresh();
							}}
						/>
					{/key}
				{:else if p.paired && local}
					{#key p.version}<Service printer={p} {profiles} onchange={refresh} {onprobe} />{/key}
				{:else if p.paired}
					<div class="lbl-muted">
						Откройте настольный MyWork на рабочем месте «{p.station}». Там можно настроить рулон и
						напечатать пробную этикетку.
					</div>
				{/if}
				<History {station} printerId={p.id} />
			{/if}
		</div>
	{:else}{#if editing === undefined}
			<div class="lbl-muted">
				{manage
					? 'Нажмите «Добавить принтер». Для NIIMBOT, Xprinter и Zebra выберите «Через драйвер». GoDEX GE330 можно подключить напрямую. Для проверки без бумаги запустите эмулятор.'
					: 'Пока нет доступных принтеров. Попросите ответственного сотрудника включить общий доступ.'}
			</div>{/if}
	{/each}
	<div class="lbl-row lbl-between">
		<h2>Профили рулонов</h2>
		{#if manage && roll === undefined}<Button size="sm" icon={Plus} onclick={() => (roll = null)}
				>Новый профиль</Button
			>{/if}
	</div>
	<div class="lbl-muted">
		Здесь хранятся образцы. Установленный рулон меняется в управлении подключённым принтером.
	</div>
	{#if manage && roll !== undefined}
		{#key roll?.id}<Profile
				initial={roll?.profile ?? catalog.profiles[0]!}
				original={roll ?? undefined}
				{profiles}
				ondone={closeProfile}
			/>{/key}
	{/if}
	<div>
		{#each profiles as p, i (i)}
			{@const entry = rolls[i - catalog.profiles.length]}
			<div class="lbl-row lbl-line">
				<div class="lbl-fill">
					<strong>{p.name}</strong> <span class="lbl-muted">{entry ? '' : ' · Встроенный'}</span>
					<div class="lbl-muted">
						{rollDetails(p)} · {p.dpi} dpi · сдвиг {p.x_shift} / {p.y_shift} тч.
					</div>
				</div>
				{#if manage && entry}
					<Button size="sm" onclick={() => (roll = entry)}>Править</Button>
					<Button
						size="sm"
						variant="ghost"
						onclick={() =>
							(confirmation = {
								title: 'Удалить профиль «' + p.name + '»?',
								description: 'Уже установленные рулоны и сохранённые макеты не изменятся.',
								run: () => deleteLabelRoll(versionOf(entry))
							})}>Удалить</Button
					>
				{/if}
			</div>
		{/each}
	</div>
</div>
{#if confirmation}
	<ConfirmDialog
		bind:open={
			() => !!confirmation,
			(v) => {
				if (!v) confirmation = null;
			}
		}
		title={confirmation.title}
		description={confirmation.description}
		confirmLabel="Подтвердить"
		onconfirm={apply}
	/>
{/if}
