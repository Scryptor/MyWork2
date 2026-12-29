<script lang="ts">
	import RollPicker from './RollPicker.svelte';
	import { modes, rollTitle, pitch, sizeText } from './rolls.js';
	import { formatMm } from '#lib/print/settings.svelte.js';
	import { untrack } from 'svelte';
	import type { LabelProfile } from '$api/LabelProfile';
	import type { LabelRoll } from '$api/LabelRoll';
	import { saveLabelRoll } from '#lib/api/labels.js';
	import { newDraftKey } from '#lib/intake/draft.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import NumberField from './NumberField.svelte';
	import { failure } from './printers.svelte.js';
	let {
		initial,
		original,
		profiles,
		onapply,
		ondone,
		busy = false
	}: {
		initial: LabelProfile;
		original?: LabelRoll;
		profiles: LabelProfile[];
		onapply?: (p: LabelProfile, sense: boolean) => void;
		ondone: () => void;
		busy?: boolean;
	} = $props();
	const current = sessionGuard();
	let profile = $state<LabelProfile>(
		untrack(() => ({
			...initial,
			...(!original && !onapply ? { name: '', id: newDraftKey() } : {})
		}))
	);
	let base = $state<number | null>(null),
		sense = $state(false),
		saving = $state(false),
		error = $state('');
	const fields = [
		['width_mm', 'Ширина, мм', 5, 105.7, false],
		['height_mm', 'Высота, мм', 5, 200, false],
		['q_length', 'Длина в команде, мм', 1, 200, true],
		['q_gap', 'Зазор, мм', 0, 30, true],
		['window_mm', 'Окно печати, мм', 1, 106, true],
		['x_shift', 'Сдвиг X, точек', -200, 200, true],
		['y_shift', 'Сдвиг Y, точек', -200, 200, true]
	] as const;
	const optional = [
		['darkness', 'Плотность', 0, 19],
		['speed', 'Скорость', 2, 4]
	] as const;
	let revision = $state(0);
	let suggested = '';
	function fill(p: LabelProfile) {
		revision++;
		error = '';
		if (onapply) {
			profile = { ...p };
			return;
		}
		const name = profile.name.trim() && profile.name !== suggested ? profile.name : '';
		suggested =
			sizeText(p.width_mm, p.height_mm) +
			' · ' +
			(p.mode === 'D' ? 'термо' : 'риббон') +
			' · ' +
			p.q_gap +
			' мм';
		profile = { ...p, id: profile.id, name: name || suggested };
	}
	const valid = $derived(
		!!profile.name.trim() &&
			fields.every(([k]) => Number.isFinite(profile[k])) &&
			Math.abs(profile.q_length - profile.height_mm) <= 1 &&
			optional.every(([k]) => profile[k] === null || Number.isFinite(profile[k]))
	);
	function copy(i: number | null) {
		if (i === null) return;
		base = i;
		fill(profiles[i]!);
	}
	async function submit() {
		if (!current() || busy || saving || !valid) return;
		const snapshot = $state.snapshot(profile);
		if (onapply) {
			onapply(snapshot, !!profile.q_gap && sense);
			return;
		}
		saving = true;
		error = '';
		try {
			await saveLabelRoll({
				id: original?.id ?? null,
				version: original?.version ?? 0,
				profile: snapshot
			});
			if (current()) ondone();
		} catch (e) {
			error = failure(e);
		} finally {
			saving = false;
		}
	}
</script>

<form
	class="lbl-flow"
	onsubmit={(e) => {
		e.preventDefault();
		void submit();
	}}
>
	<div class="lbl-row">
		<RollPicker
			initial={profile}
			setup
			disabled={busy || saving}
			onpick={(p) => {
				base = null;
				fill(p);
			}}
		/>
		{#if Number.isFinite(pitch(profile))}
			<span class="lbl-muted">Шаг подачи {formatMm(pitch(profile))} мм</span>
		{/if}
	</div>
	<div class="lbl-grid">
		<Select
			label="Взять параметры из профиля"
			placeholder="Выберите рулон"
			items={profiles.map((p, value) => ({ value, label: rollTitle(p) }))}
			bind:value={() => base, copy}
		/>
		<TextInput label="Название рулона" maxlength={120} bind:value={profile.name} />
		<Select
			label="Режим"
			items={modes}
			bind:value={
				() => profile.mode,
				(v) => {
					if (v) profile.mode = v;
				}
			}
		/>
		<Select
			label="Разрешение"
			items={[203, 300, 600].map((value) => ({ value, label: value + ' dpi' }))}
			bind:value={
				() => profile.dpi,
				(v) => {
					if (v) profile.dpi = v;
				}
			}
		/>
	</div>
	{#key revision}
		<div class="lbl-grid">
			{#each fields as [k, label, min, max, integer] (k)}
				<NumberField
					{label}
					{min}
					{max}
					{integer}
					value={profile[k]}
					onchange={(v) => (profile[k] = v ?? NaN)}
				/>
			{/each}
			{#each optional as [k, label, min, max] (k)}
				<NumberField
					optional
					{label}
					{min}
					{max}
					integer
					value={profile[k]}
					hint="Пусто — как на принтере"
					onchange={(v) => (profile[k] = v)}
					oninvalid={(bad) => {
						if (bad) profile[k] = NaN;
					}}
				/>
			{/each}
		</div>
	{/key}
	{#if Math.abs(profile.q_length - profile.height_mm) > 1}<div class="lbl-error">
			Длина в команде должна отличаться от высоты не более чем на 1 мм.
		</div>{/if}
	<Textarea label="Примечание" bind:value={profile.notes} maxlength={1000} />
	{#if profile.calibrated}<div class="lbl-muted">{profile.calibrated}</div>{/if}
	{#if onapply && profile.q_gap > 0}
		<Checkbox
			label="Повторно настроить датчик зазора"
			hint="При смене длины, зазора или режима MyWork сам добавит настройку датчика."
			bind:checked={sense}
		/>
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	<div class="lbl-row">
		<Button type="submit" variant="primary" busy={saving || busy} disabled={!valid}
			>{onapply ? 'Применить рулон' : 'Сохранить профиль'}</Button
		>
		<Button onclick={ondone} disabled={busy || saving}>Закрыть</Button>
	</div>
</form>
