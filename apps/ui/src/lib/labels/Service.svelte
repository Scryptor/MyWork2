<script lang="ts">
	import { onMount } from 'svelte';
	import type { LabelService } from '$api/LabelService';
	import type { LabelPrinter } from '$api/LabelPrinter';
	import type { LabelProfile } from '$api/LabelProfile';
	import type { Setting } from '$api/Setting';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { confirmLabelInspection } from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import {
		type Config,
		failure,
		service,
		proof,
		localQueues,
		sameRoll
	} from './printers.svelte.js';
	import { rollDetails, sizeText } from './rolls.js';
	import NumberField from './NumberField.svelte';
	import Profile from './Profile.svelte';
	import Calibration from './Calibration.svelte';
	let {
		printer,
		profiles,
		onchange,
		onprobe
	}: {
		printer: LabelPrinter;
		profiles: LabelProfile[];
		onchange: () => Promise<void>;
		onprobe: (p: LabelPrinter) => void;
	} = $props();
	const fields: { key: Setting; label: string; min: number; max: number }[] = [
		{ key: 'darkness', label: 'Плотность', min: 0, max: 19 },
		{ key: 'speed', label: 'Скорость', min: 2, max: 4 },
		{ key: 'stop', label: 'Положение остановки', min: 0, max: 40 },
		{ key: 'left_margin', label: 'Левое поле', min: 0, max: 399 },
		{ key: 'vertical_offset', label: 'Вертикальный сдвиг', min: -100, max: 100 },
		{ key: 'feed_key', label: 'Клавиша подачи', min: 0, max: 2 },
		{ key: 'autosense', label: 'Автонастройка датчика', min: 0, max: 3 },
		{ key: 'buzzer', label: 'Звук', min: 0, max: 1 }
	];
	let key = $state<Setting>('darkness'),
		number = $state<number | null>(null);
	const field = $derived(fields.find((f) => f.key === key)!);
	const labels: Record<keyof Config, string> = {
		model: 'Модель',
		firmware: 'Прошивка',
		serial: 'Заводской номер',
		mode: 'Режим',
		sensor: 'Датчик',
		width: 'Окно',
		q_length: 'Длина',
		q_gap: 'Зазор',
		speed: 'Скорость',
		darkness: 'Плотность',
		stop: 'Остановка',
		left_margin: 'Левое поле',
		vertical_offset: 'По вертикали'
	};
	let busy = $state(false),
		error = $state(''),
		panel = $state(''),
		checked = $state(false);
	let config = $state.raw<Config | null>(null);
	let action = $state.raw<LabelService | null>(null);
	let version = 0;
	const same = sessionGuard();
	let queue = $state('');
	let queueError = $state('');
	const unavailable = $derived(printer.system && !queue);
	let loading = $state(false);
	async function readQueue() {
		if (loading || !same()) return;
		loading = true;
		queueError = '';
		try {
			const names = await localQueues();
			if (!same()) return;
			queue = names.find((item) => item.id === printer.id)?.name ?? '';
			if (!queue)
				queueError = 'Привязка не найдена на этом компьютере. Обновите список принтеров MyWork.';
		} catch (e) {
			if (same()) queueError = failure(e);
		} finally {
			loading = false;
		}
	}
	onMount(() => {
		if (printer.system) void readQueue();
	});

	const desc = $derived.by(() => {
		if (action?.kind === 'feed') return 'Принтер протянет одну этикетку.';
		if (action?.kind === 'setting')
			return field.label + ' · ' + action.value + '. Изменение будет записано на принтер.';
		if (action?.kind !== 'apply') return '';
		const p = action.profile;
		if (printer.system && !printer.pending && sameRoll(printer.profile, p))
			return 'Параметры рулона уже сохранены. Очередь печати не изменится.';
		const warning = ' Ожидающие задания будут сняты. Проверьте макет перед новой отправкой.';
		if (printer.system)
			return (
				'В MyWork будет установлен размер ' +
				sizeText(p.width_mm, p.height_mm) +
				' при ' +
				p.dpi +
				' dpi. Сверьте размер бумаги в драйвере.' +
				warning
			);
		return (
			'Убедитесь, что установлен рулон ' +
			rollDetails(p) +
			(p.mode === 'T' ? ' с риббоном.' : ' для прямой термопечати.') +
			(p.q_gap ? ' При настройке датчика принтер может протянуть несколько этикеток.' : '') +
			warning
		);
	});
	function confirm(cmd: LabelService) {
		action = cmd;
		version = printer.version;
	}
	async function execute(cmd: LabelService | null) {
		if (busy || unavailable || !same()) return;
		busy = true;
		error = '';
		try {
			if (cmd?.kind !== 'read' && version !== printer.version)
				throw new Error('Состояние принтера изменилось. Проверьте параметры заново.');
			if (!cmd) {
				const code = await proof(printer.id, { kind: 'inspect' });
				if (same()) await confirmLabelInspection({ id: printer.id, proof: code });
			} else {
				const report = await service(printer, cmd);
				config = report.configuration;
			}
			if (same()) {
				panel = cmd?.kind === 'read' ? 'config' : '';
				toast.show({
					message:
						cmd?.kind === 'read'
							? 'Параметры прочитаны'
							: cmd?.kind === 'feed'
								? 'Команда подачи выполнена'
								: !cmd
									? 'Проверка ленты подтверждена'
									: printer.system
										? 'Размер рулона сохранён в MyWork'
										: 'Принтер подтвердил настройку',
					tone: 'success'
				});
			}
		} catch (e) {
			error = failure(e);
		} finally {
			if (same()) await onchange();
			busy = false;
		}
	}
</script>

<div class="lbl-flow">
	<h3>На этом компьютере</h3>
	{#if printer.system}
		{#if queue}
			<div>Принтер в системе · <strong><bdi>{queue}</bdi></strong></div>
		{:else if queueError}
			<Callout tone="warning">{queueError}</Callout>
			<div><Button size="sm" onclick={() => void readQueue()}>Повторить проверку</Button></div>
		{:else}
			<div role="status">Проверяем имя принтера…</div>
		{/if}
		{#if !printer.online && !printer.paused}
			<Callout tone="warning">
				Проверьте питание и список принтеров на этом компьютере. Восстановите очередь с прежним
				именем и нажмите «Обновить». Если имя изменилось, отзовите привязку и выберите принтер
				заново. MyWork не перенаправит задания на другой принтер.
			</Callout>
		{/if}
	{/if}
	{#if printer.paused}
		<Callout tone="warning">
			Сначала проверьте, сколько этикеток вышло.{printer.system
				? ' Откройте очередь печати компьютера и убедитесь, что в ней нет незавершённого задания.'
				: ''} Повторная отправка может привести к дубликатам.
		</Callout>
	{:else if printer.pending && !unavailable}
		<Callout tone="info">
			Нажмите «Настроить рулон», сверьте размеры этикетки и нажмите «Применить рулон». Затем станет
			доступна пробная печать.
		</Callout>
	{:else if printer.online && !unavailable}
		<div class="lbl-muted">
			«Пробная печать» откроет предпросмотр. Проверьте размер и нажмите «Печатать пробу».
		</div>
	{/if}
	<div class="lbl-row">
		{#if !printer.system}
			<Button disabled={busy} onclick={() => void execute({ kind: 'read' })}
				>Прочитать настройки</Button
			>
		{/if}
		{#if printer.paused}
			<Button
				disabled={busy || unavailable}
				onclick={() => {
					version = printer.version;
					checked = true;
				}}>Проверить ленту</Button
			>
		{:else}
			<Button
				disabled={busy || unavailable}
				variant={printer.pending ? 'primary' : 'secondary'}
				onclick={() => (panel = panel === 'profile' ? '' : 'profile')}>Настроить рулон</Button
			>
			<Button
				disabled={busy || printer.pending || !printer.online || unavailable}
				variant={printer.pending ? 'secondary' : 'primary'}
				onclick={() => {
					if (same()) onprobe(printer);
				}}>Пробная печать</Button
			>
			{#if !printer.system}
				<Button disabled={busy || printer.pending} onclick={() => confirm({ kind: 'feed' })}
					>Подать этикетку</Button
				>
				<Button
					disabled={busy || printer.pending}
					onclick={() => (panel = panel === 'photo' ? '' : 'photo')}>Калибровка по фото</Button
				>
				<Button
					disabled={busy || printer.pending}
					onclick={() => (panel = panel === 'setting' ? '' : 'setting')}
					>Параметры устройства</Button
				>
			{/if}
		{/if}
	</div>
	{#if printer.system}
		<details>
			<summary>Проба не вышла или обрезана?</summary>
			<div class="lbl-muted">
				Проверьте очередь печати компьютера и ленту перед повтором. Если печать приостановлена,
				устраните ошибку в системе. Если часть наклейки обрезана, сверьте ширину, высоту и
				разрешение в MyWork с параметрами драйвера. Отключите подгонку по размеру страницы.
			</div>
		</details>
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	{#if panel === 'config' && config}
		<div class="lbl-grid">
			{#each Object.entries(labels) as [k, title] (k)}
				{@const value = config[k as keyof Config]}
				{#if value != null}<div class="lbl-muted">{title} <strong>{value}</strong></div>{/if}
			{/each}
		</div>
	{:else if !printer.paused}
		{#if panel === 'profile'}
			<Profile
				initial={printer.profile}
				system={printer.system}
				direct={!printer.system && !printer.emulator}
				{profiles}
				{busy}
				ondone={() => (panel = '')}
				onapply={(profile, sense) => confirm({ kind: 'apply', profile, sense })}
			/>
		{:else if panel === 'photo'}
			<Calibration
				{printer}
				onapply={(profile) => confirm({ kind: 'apply', profile, sense: false })}
			/>
		{:else if panel === 'setting'}
			<div class="lbl-grid">
				<Select
					label="Параметр устройства"
					items={fields.map((f) => ({ value: f.key, label: f.label }))}
					bind:value={
						() => key,
						(v) => {
							key = v ?? 'darkness';
							number = null;
						}
					}
				/>
				{#key key}<NumberField
						label="Значение"
						value={number}
						hint={field.min + '…' + field.max}
						min={field.min}
						max={field.max}
						integer
						onchange={(v) => (number = v)}
					/>{/key}
			</div>
			<div class="lbl-row">
				<Button
					disabled={busy || number === null}
					onclick={() => confirm({ kind: 'setting', key, value: number! })}
					>Записать параметр</Button
				>
			</div>
		{/if}
	{/if}
</div>
{#if action}
	{@const cmd = action}
	<ConfirmDialog
		bind:open={
			() => !!action,
			(v) => {
				if (!v) action = null;
			}
		}
		title={printer.system
			? 'Применить рулон для «' + printer.name + '»?'
			: printer.emulator
				? 'Изменить эмулятор?'
				: 'Выполнить на принтере «' + printer.name + '»?'}
		description={desc}
		confirmLabel={printer.system ? 'Применить' : 'Выполнить'}
		tone="primary"
		onconfirm={() => execute(cmd)}
	/>
{/if}
<ConfirmDialog
	bind:open={checked}
	title="Лента проверена?"
	description={printer.system
		? 'Проверьте очередь печати на компьютере и пересчитайте вышедшие этикетки. Убедитесь, что задание больше не ожидает печати. MyWork разблокирует очередь. Задание с неизвестным результатом не повторится.'
		: 'Убедитесь, что задание завершилось или лента остановлена. После подтверждения MyWork разблокирует очередь. Задание с неизвестным результатом не повторится.'}
	tone="primary"
	confirmLabel="Лента проверена"
	onconfirm={() => execute(null)}
/>

<style>
	summary {
		cursor: pointer;
		color: var(--accent-text);
		font-size: var(--text-sm);
	}
	bdi {
		white-space: pre-wrap;
	}
</style>
