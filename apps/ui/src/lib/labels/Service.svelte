<script lang="ts">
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
	import { type Config, failure, service, proof } from './printers.svelte.js';
	import { rollDetails } from './rolls.js';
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
	const desc = $derived(
		action?.kind === 'feed'
			? 'Принтер протянет одну этикетку.'
			: action?.kind === 'apply'
				? 'Убедитесь, что установлен рулон ' +
					rollDetails(action.profile) +
					(action.profile.mode === 'T' ? ' с риббоном.' : ' для прямой термопечати.') +
					(action.profile.q_gap
						? ' При настройке датчика принтер может протянуть несколько этикеток.'
						: '') +
					' Ожидающие задания придётся проверить заново.'
				: action?.kind === 'setting'
					? field.label + ' · ' + action.value + '. Изменение будет записано на принтер.'
					: ''
	);
	function confirm(cmd: LabelService) {
		action = cmd;
		version = printer.version;
	}
	async function execute(cmd: LabelService | null) {
		if (busy || !same()) return;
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
	<div class="lbl-row">
		<Button disabled={busy} onclick={() => void execute({ kind: 'read' })}
			>Прочитать настройки</Button
		>
		{#if printer.paused}
			<Button
				disabled={busy}
				onclick={() => {
					version = printer.version;
					checked = true;
				}}>Проверить ленту</Button
			>
		{:else}
			<Button
				disabled={busy}
				variant={printer.pending ? 'primary' : 'secondary'}
				onclick={() => (panel = panel === 'profile' ? '' : 'profile')}>Настроить рулон</Button
			>
			<Button disabled={busy || printer.pending} onclick={() => confirm({ kind: 'feed' })}
				>Подать этикетку</Button
			>
			<Button disabled={busy || printer.pending} onclick={() => onprobe(printer)}
				>Пробная печать</Button
			>
			<Button
				disabled={busy || printer.pending}
				onclick={() => (panel = panel === 'photo' ? '' : 'photo')}>Калибровка по фото</Button
			>
			<Button
				disabled={busy || printer.pending}
				onclick={() => (panel = panel === 'setting' ? '' : 'setting')}>Параметры устройства</Button
			>
		{/if}
	</div>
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
		title={printer.emulator
			? 'Изменить эмулятор?'
			: 'Выполнить на принтере «' + printer.name + '»?'}
		description={desc}
		confirmLabel="Выполнить"
		tone="primary"
		onconfirm={() => execute(cmd)}
	/>
{/if}
<ConfirmDialog
	bind:open={checked}
	title="Лента проверена?"
	description="Убедитесь, что задание завершилось или лента остановлена. После подтверждения MyWork разблокирует очередь. Задание с неизвестным результатом не повторится."
	tone="primary"
	confirmLabel="Лента проверена"
	onconfirm={() => execute(null)}
/>
