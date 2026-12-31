<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import type { LabelPrinter } from '$api/LabelPrinter';
	import type { LabelProfile } from '$api/LabelProfile';
	import { saveLabelPrinter } from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { failure, pair } from './printers.svelte.js';
	import { rollTitle } from './rolls.js';
	import RollPicker from './RollPicker.svelte';
	import SystemRoll from './SystemRoll.svelte';
	import Connect from './Connect.svelte';

	let {
		printer,
		profiles,
		onsaved,
		oncancel
	}: {
		printer: LabelPrinter | null;
		profiles: LabelProfile[];
		onsaved: (p: LabelPrinter, issue?: string) => void;
		oncancel: () => void;
	} = $props();

	const desktop = isTauri();
	const same = sessionGuard();
	let live = true;
	onDestroy(() => {
		live = false;
	});
	let name = $state(untrack(() => printer?.name ?? ''));
	let station = $state(untrack(() => printer?.station ?? ''));
	let shared = $state(untrack(() => printer?.shared ?? false));
	let kind = $state(
		untrack(() =>
			printer?.emulator ? 'emulator' : printer && !printer.system ? 'direct' : 'system'
		)
	);
	const system = $derived(kind === 'system');
	const emulator = $derived(kind === 'emulator');
	let roll = $state(0);
	let custom = $state.raw<LabelProfile>();
	const choices = $derived(custom ? [...profiles, custom] : profiles);
	const paper = $derived(choices[roll] ?? profiles[0]!);
	let connection = $state<Connect>();
	let driverRoll = $state<SystemRoll>();
	const target = $derived(connection?.selected());
	const profile = $derived(printer?.profile ?? (system ? driverRoll?.profile() : paper));
	const canSave = $derived(
		!!name.trim() &&
			!!station.trim() &&
			!!profile &&
			(system || emulator || profile.dpi === 300) &&
			(!!printer || (desktop ? !!target : !system))
	);
	let error = $state(''),
		busy = $state(false);

	function switchMethod(method: string | null) {
		if (!method || method === kind) return;
		kind = method;
		if (method === 'direct' && paper.dpi !== 300) roll = profiles.findIndex((p) => p.dpi === 300);
		if (!name || name === 'GoDEX GE330' || name === 'Тест печати')
			name = method === 'direct' ? 'GoDEX GE330' : method === 'emulator' ? 'Тест печати' : '';
		error = '';
	}
	async function save() {
		if (busy || !canSave || !profile || !same()) return;
		busy = true;
		error = '';
		try {
			const destination = await connection?.verify();
			if (!live || !same() || (!printer && desktop && !destination)) return;
			const result = await saveLabelPrinter({
				id: printer?.id ?? null,
				version: printer?.version ?? 0,
				name,
				station,
				shared,
				emulator,
				system,
				profile
			});
			if (!live || !same()) return;
			if (destination) {
				try {
					const connected = await pair(result, destination);
					if (live && same()) onsaved(connected);
				} catch (e) {
					if (live && same()) onsaved(result, failure(e));
				}
			} else onsaved(result);
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
</script>

<form
	class="lbl-flow lbl-panel"
	onsubmit={(e) => {
		e.preventDefault();
		void save();
	}}
>
	<h2>{printer ? 'Имя и общий доступ' : 'Новый принтер этикеток'}</h2>
	{#if !printer}
		<h3>1. Как подключить принтер?</h3>
		<div>
			<SegmentedControl
				label="Способ подключения"
				options={[
					{ value: 'system', label: 'Через драйвер' },
					{ value: 'direct', label: 'GoDEX GE330' },
					{ value: 'emulator', label: 'Эмулятор' }
				]}
				disabled={busy}
				bind:value={() => kind, switchMethod}
			/>
		</div>
		{#if desktop}
			{#key kind}<Connect bind:this={connection} {system} {emulator} disabled={busy} />{/key}
		{:else if system}
			<Callout tone="info"
				>Чтобы выбрать NIIMBOT, Xprinter, Zebra или другой установленный принтер, откройте «Этикетки
				→ Принтеры» в настольной программе на компьютере с драйвером.</Callout
			>
		{:else}
			<Callout tone="info">
				В браузере можно сохранить параметры заранее. Затем откройте «Этикетки → Принтеры» в
				настольном MyWork, нажмите «Управление» и {emulator
					? 'запустите эмулятор.'
					: 'подключите GoDEX по USB или локальной сети.'}
			</Callout>
		{/if}
	{/if}
	{#if printer || desktop || !system}
		{#if !printer}
			<h3>2. Какой рулон установлен?</h3>
			{#if system}
				<SystemRoll bind:this={driverRoll} {profiles} disabled={busy} />
			{:else}
				<div class="lbl-grid">
					<Select
						label="Первый рулон"
						items={choices.map((p, value) => ({
							value,
							label: rollTitle(p) + ' · ' + p.dpi + ' dpi',
							disabled: !emulator && p.dpi !== 300
						}))}
						disabled={busy}
						bind:value={() => roll, (v) => (roll = v ?? 0)}
					/>
					<div class="sizes">
						<RollPicker
							initial={paper}
							setup
							disabled={busy}
							onpick={(p) => {
								custom = p;
								roll = profiles.length;
							}}
						/>
					</div>
				</div>
				<div class="lbl-muted">
					{emulator
						? 'Выберите размер для проверки макета.'
						: 'Для прямого подключения GoDEX GE330 нужен профиль 300 dpi.'}
					Если нужного рулона нет, нажмите «Размеры этикеток».
				</div>
			{/if}
			<h3>3. Как найти принтер в MyWork?</h3>
		{/if}
		<div class="lbl-grid">
			<TextInput
				label="Название принтера"
				bind:value={name}
				maxlength={80}
				disabled={busy}
				placeholder="Этикетки у кассы"
			/>
			<TextInput
				label="Рабочее место"
				bind:value={station}
				maxlength={80}
				disabled={busy}
				placeholder="Приёмка"
			/>
		</div>
		<Checkbox label="Доступен другим рабочим местам" bind:checked={shared} disabled={busy} />
		{#if shared}
			<div class="lbl-muted">
				Сотрудники смогут печатать этикетки с других рабочих мест, пока на этом компьютере работает
				MyWork. Для этого нужно право «Печать этикеток».
			</div>
		{:else if printer?.shared}
			<div class="lbl-muted">
				После отключения доступа MyWork снимет ожидающие задания с других рабочих мест.
			</div>
		{/if}
		{#if !printer && !canSave && !busy}
			<div class="lbl-muted" role="status">
				{desktop && !target
					? system
						? 'Выберите принтер в списке выше.'
						: 'Выберите устройство USB или укажите адрес и порт.'
					: !profile
						? 'Укажите размер этикетки и разрешение принтера.'
						: 'Заполните название принтера и рабочее место.'}
			</div>
		{/if}
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	<div class="lbl-row">
		{#if printer || desktop || !system}
			<Button type="submit" variant="primary" disabled={!canSave} {busy}>
				{printer
					? 'Сохранить принтер'
					: !desktop
						? 'Сохранить без подключения'
						: emulator
							? 'Сохранить и запустить'
							: 'Сохранить и подключить'}
			</Button>
		{/if}
		<Button disabled={busy} onclick={oncancel}>Отмена</Button>
	</div>
</form>

<style>
	h3 {
		margin-top: var(--space-1);
	}
	.sizes {
		align-self: end;
	}
</style>
