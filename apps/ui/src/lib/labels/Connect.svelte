<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import type { LabelPrinter } from '$api/LabelPrinter';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { listPrinters } from '#lib/print/platform.js';
	import Callout from '#lib/ui/Callout.svelte';
	import Button from '#lib/ui/Button.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import RadioList from '#lib/ui/RadioList.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import { type Port, type Target, ports, pair, failure } from './printers.svelte.js';
	import NumberField from './NumberField.svelte';

	let {
		printer,
		ondone,
		system = printer?.system,
		emulator = printer?.emulator,
		disabled = false
	}: {
		printer?: LabelPrinter;
		ondone?: () => void;
		system?: boolean;
		emulator?: boolean;
		disabled?: boolean;
	} = $props();

	let kind = $state('usb'),
		scanning = $state(false),
		busy = $state(false),
		error = $state('');
	let devices = $state.raw<Port[]>([]);
	let key = $state<string | null>(null);
	let ip = $state(''),
		port = $state<number | null>(9100);
	const same = sessionGuard();
	let live = true;
	let scanFailed = $state(false);
	const locked = $derived(disabled || busy || scanning);
	const deviceKey = (device: Port) => JSON.stringify(device.target);
	const chosen = $derived(devices.find((d) => deviceKey(d) === key));
	const address = $derived(ip.trim());
	const validIp = $derived(
		/^(?:10\.|172\.(?:1[6-9]|2\d|3[01])\.|192\.168\.|169\.254\.)/.test(address)
			? address.split('.').length === 4 &&
					address.split('.').every((s) => /^(0|[1-9]\d{0,2})$/.test(s) && Number(s) <= 255)
			: /^f[cd][0-9a-f]{2}:[0-9a-f:]+$/i.test(address) && URL.canParse('http://[' + address + ']')
	);
	const target = $derived<Target | null>(
		emulator
			? { kind: 'emulator' }
			: kind === 'tcp'
				? validIp && port
					? { kind: 'tcp', ip: address, port }
					: null
				: scanning
					? null
					: (chosen?.target ?? null)
	);

	// До регистрации повторно сверяем имя. При пропаже выбранной очереди сбрасываем выбор.
	export function selected() {
		return target;
	}
	export async function verify() {
		if (target && target.kind !== 'emulator' && target.kind !== 'tcp') await scan();
		return live && same() ? target : null;
	}
	async function scan() {
		if (scanning || !same()) return;
		const previous = chosen;
		scanFailed = false;
		scanning = true;
		error = '';
		try {
			const list: Port[] = system
				? (await listPrinters()).map(({ name }) => ({ name, target: { kind: 'system', name } }))
				: await ports();
			if (!live || !same()) return;
			const seen = new SvelteSet<string>();
			devices = list.filter((d) => {
				const id = deviceKey(d);
				if (!d.name.trim() || seen.has(id)) return false;
				seen.add(id);
				return true;
			});
			if (previous && !seen.has(deviceKey(previous))) {
				key = null;
				error =
					'Принтер «' +
					previous.name +
					'» не найден. Восстановите подключение и обновите список. Другой принтер не выбран.';
			}
		} catch (e) {
			devices = [];
			scanFailed = true;
			key = null;
			error = failure(e);
		} finally {
			scanning = false;
		}
	}
	async function bindHere() {
		if (!printer || !target || locked || !same()) return;
		const current = printer;
		busy = true;
		error = '';
		try {
			const destination = await verify();
			if (!destination || !live || !same()) return;
			await pair(current, destination);
			if (live && same()) ondone?.();
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
	onMount(() => {
		if (!emulator) void scan();
	});
	onDestroy(() => {
		live = false;
	});
</script>

<div class="lbl-flow">
	{#if printer}<h3>Подключение к этому компьютеру</h3>{/if}
	{#if emulator}
		<div class="lbl-muted">
			Эмулятор принимает задания, пока открыт настольный MyWork. Бумага и физический принтер не
			нужны.
		</div>
	{:else}
		{#if system}
			<div>
				Для NIIMBOT B1 Pro, Xprinter, Zebra и других моделей с драйвером. Выберите точное имя, как в
				настройках печати компьютера.
			</div>
		{:else}
			<div>
				<SegmentedControl
					label="Подключение"
					options={[
						{ value: 'usb', label: 'USB' },
						{ value: 'tcp', label: 'По локальной сети' }
					]}
					disabled={locked}
					bind:value={
						() => kind,
						(v) => {
							kind = v ?? 'usb';
							key = null;
							error = '';
						}
					}
				/>
			</div>
		{/if}
		{#if kind === 'usb'}
			{#if devices.length}
				<div class="devices">
					<RadioList
						ariaLabel={system ? 'Принтеры этого компьютера' : 'Устройства USB'}
						items={devices}
						key={deviceKey}
						bind:value={key}
						disabled={locked}
					>
						{#snippet row(device)}<bdi>{device.name}</bdi>{/snippet}
					</RadioList>
				</div>
			{:else if !scanning && !scanFailed}
				<Callout tone="warning">
					{system
						? 'Принтеров в списке нет. Установите драйвер для своей модели, добавьте принтер в настройках компьютера и обновите список.'
						: 'GoDEX не найден. Включите принтер, подключите USB-кабель к этому компьютеру и обновите список.'}
				</Callout>
			{/if}
			<div class="lbl-row">
				<Button disabled={locked} onclick={() => void scan()}
					>{system ? 'Обновить список' : 'Обновить USB'}</Button
				>
				{#if scanning}<span role="status">Ищем принтеры…</span>{/if}
			</div>
			{#if system}
				<details open={!devices.length && !scanning}>
					<summary>Нет нужного принтера?</summary>
					<ol class="lbl-muted">
						<li>Проверьте питание и подключение принтера к этому компьютеру.</li>
						<li>
							Для NIIMBOT B1 Pro в Windows на сайте NIIMBOT откройте Download → Third-Party Software
							Drivers → Windows Driver (New). Одной программы NIIMBOT for PC (Driver-Free)
							недостаточно.
						</li>
						<li>Для Xprinter или Zebra скачайте драйвер своей модели с сайта производителя.</li>
						<li>
							В настройках компьютера откройте «Принтеры и сканеры». Добавьте принтер, проверьте
							печать из системы и нажмите здесь «Обновить список».
						</li>
					</ol>
				</details>
			{/if}
		{:else}
			<div class="lbl-grid">
				<TextInput
					label="IP-адрес принтера"
					disabled={locked}
					bind:value={ip}
					placeholder="192.168.1.25"
					error={address && !validIp ? 'Укажите локальный IP-адрес принтера' : undefined}
				/>
				<NumberField
					label="Порт TCP"
					min={1}
					max={65535}
					integer
					disabled={locked}
					value={port}
					onchange={(v) => (port = v)}
				/>
			</div>
			<div class="lbl-muted">
				Подключите принтер и компьютер к одной сети. Узнайте IP-адрес в настройках принтера.
				Оставьте порт 9100, если его не меняли.
			</div>
		{/if}
		{#if !system}
			<div class="lbl-muted">
				Закройте другие программы печати. MyWork проверит модель и серийный номер. После подключения
				настройте установленный рулон.
			</div>
		{/if}
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	{#if printer}
		<div>
			<Button variant="primary" disabled={!target || locked} {busy} onclick={() => void bindHere()}
				>{emulator ? 'Запустить эмулятор' : 'Подключить принтер'}</Button
			>
		</div>
	{/if}
</div>

<style>
	.devices {
		padding: var(--space-1);
		max-height: 14rem;
		overflow: auto;
	}
	bdi {
		white-space: pre-wrap;
	}
	ol {
		display: grid;
		gap: var(--space-1);
		padding-inline-start: var(--space-5);
		margin-block: var(--space-1);
	}
	summary {
		cursor: pointer;
		color: var(--accent-text);
		font-size: var(--text-sm);
	}
</style>
