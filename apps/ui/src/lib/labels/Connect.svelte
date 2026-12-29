<script lang="ts">
	import { onMount } from 'svelte';
	import type { LabelPrinter } from '$api/LabelPrinter';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import Callout from '#lib/ui/Callout.svelte';
	import Button from '#lib/ui/Button.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import { type Port, type Target, ports, pair, failure } from './printers.svelte.js';
	import NumberField from './NumberField.svelte';
	let { printer, ondone }: { printer: LabelPrinter; ondone: () => void } = $props();
	let kind = $state('usb'),
		busy = $state(false),
		error = $state('');
	let devices = $state.raw<Port[]>([]);
	let index = $state<number | null>(null);
	let ip = $state(''),
		port = $state<number | null>(9100);
	const same = sessionGuard();
	const target = $derived<Target | null>(
		printer.emulator
			? { kind: 'emulator' }
			: kind === 'tcp'
				? ip.trim() && port
					? { kind: 'tcp', ip: ip.trim(), port }
					: null
				: index === null
					? null
					: (devices[index]?.target ?? null)
	);
	async function scan() {
		busy = true;
		error = '';
		index = null;
		try {
			devices = await ports();
			if (devices.length === 1) index = 0;
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
	async function bindHere() {
		if (!target || busy || !same()) return;
		busy = true;
		error = '';
		try {
			await pair(printer, target);
			if (same()) ondone();
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
	onMount(() => {
		if (!printer.emulator) void scan();
	});
</script>

<div class="lbl-flow">
	<h3>Подключение к этому компьютеру</h3>
	{#if !printer.emulator}
		<SegmentedControl
			label="Подключение"
			options={[
				{ value: 'usb', label: 'USB' },
				{ value: 'tcp', label: 'По локальной сети' }
			]}
			disabled={busy}
			bind:value={
				() => kind,
				(v) => {
					kind = v ?? 'usb';
					error = '';
				}
			}
		/>
		{#if kind === 'usb'}
			<div class="lbl-row">
				<div class="lbl-fill">
					<Select
						ariaLabel="Устройство USB"
						placeholder={devices.length ? 'Выберите устройство' : 'GoDEX не найден'}
						items={devices.map((d, value) => ({ value, label: d.name }))}
						disabled={busy || !devices.length}
						bind:value={index}
					/>
				</div>
				<Button disabled={busy} onclick={() => void scan()}>Обновить USB</Button>
			</div>
		{:else}
			<div class="lbl-grid">
				<TextInput label="IP-адрес принтера" bind:value={ip} placeholder="192.168.1.25" />
				<NumberField
					label="Порт TCP"
					min={1}
					max={65535}
					integer
					value={port}
					onchange={(v) => (port = v)}
				/>
			</div>
		{/if}
		<div class="lbl-muted">
			Закройте другие программы, которые работают с принтером. MyWork проверит модель и серийный
			номер. После подключения настройте установленный рулон.
		</div>
	{:else}
		<div class="lbl-muted">
			Эмулятор принимает задания, пока открыт настольный MyWork. Бумага и физический принтер не
			нужны.
		</div>
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	<div>
		<Button variant="primary" disabled={!target} {busy} onclick={() => void bindHere()}
			>{printer.emulator ? 'Запустить эмулятор' : 'Подключить принтер'}</Button
		>
	</div>
</div>
