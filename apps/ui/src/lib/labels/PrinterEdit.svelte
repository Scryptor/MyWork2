<script lang="ts">
	import RollPicker from './RollPicker.svelte';
	import { rollTitle } from './rolls.js';
	import { untrack } from 'svelte';
	import type { LabelPrinter } from '$api/LabelPrinter';
	import type { LabelProfile } from '$api/LabelProfile';
	import { saveLabelPrinter } from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { failure } from './printers.svelte.js';
	let {
		printer,
		profiles,
		onsaved,
		oncancel
	}: {
		printer: LabelPrinter | null;
		profiles: LabelProfile[];
		onsaved: (p: LabelPrinter) => void;
		oncancel: () => void;
	} = $props();
	let name = $state(untrack(() => printer?.name ?? 'GoDEX GE330'));
	let station = $state(untrack(() => printer?.station ?? ''));
	let shared = $state(untrack(() => printer?.shared ?? false));
	let emulator = $state(untrack(() => printer?.emulator ?? false));
	let roll = $state(0);
	let custom = $state.raw<LabelProfile>();
	const choices = $derived(custom ? [...profiles, custom] : profiles);
	const paper = $derived(choices[roll] ?? profiles[0]!);
	let error = $state(''),
		busy = $state(false);
	const same = sessionGuard();
	async function save() {
		if (busy || !same()) return;
		busy = true;
		error = '';
		try {
			const result = await saveLabelPrinter({
				id: printer?.id ?? null,
				version: printer?.version ?? 0,
				name,
				station,
				shared,
				emulator,
				profile: printer?.profile ?? paper
			});
			if (same()) onsaved(result);
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
</script>

<form
	class="lbl-flow"
	onsubmit={(e) => {
		e.preventDefault();
		void save();
	}}
>
	<h2>{printer ? 'Имя и общий доступ' : 'Новый термопринтер'}</h2>
	<div class="lbl-grid">
		<TextInput label="Название принтера" bind:value={name} maxlength={80} />
		<TextInput label="Рабочее место" bind:value={station} maxlength={80} placeholder="Приёмка" />
		{#if !printer}
			<Select
				label="Первый рулон"
				items={choices.map((p, value) => ({
					value,
					label: rollTitle(p),
					disabled: !emulator && p.dpi !== 300
				}))}
				bind:value={() => roll, (v) => (roll = v ?? 0)}
			/>
		{/if}
	</div>
	{#if !printer}
		<div class="lbl-row">
			<RollPicker
				initial={paper}
				setup
				disabled={busy}
				onpick={(p) => {
					custom = p;
					roll = profiles.length;
				}}
			/>
			<span class="lbl-muted">{rollTitle(paper)}</span>
		</div>
		<Checkbox
			label="Эмулятор без физической печати"
			bind:checked={
				() => emulator,
				(v) => {
					emulator = v;
					if (!v && paper.dpi !== 300) roll = 0;
					if (name === 'GoDEX GE330' || name === 'Тест печати')
						name = v ? 'Тест печати' : 'GoDEX GE330';
				}
			}
		/>
	{/if}
	<Checkbox label="Доступен другим рабочим местам" bind:checked={shared} />
	<div class="lbl-muted">
		{shared
			? 'Сотрудники с правом печати смогут отправлять задания из приложения, браузера и с телефона.'
			: printer?.shared
				? 'Снятие общего доступа отменит удалённые задания, ожидающие передачи.'
				: 'Печатать можно только из приложения на подключённом компьютере.'}
	</div>
	{#if !printer}<div class="lbl-muted">
			После сохранения подключите устройство в настольном MyWork. До этого печать недоступна.
		</div>{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	<div class="lbl-row">
		<Button type="submit" variant="primary" disabled={!name.trim() || !station.trim()} {busy}
			>Сохранить принтер</Button
		>
		<Button disabled={busy} onclick={oncancel}>Отмена</Button>
	</div>
</form>
