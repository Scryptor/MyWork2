<script lang="ts">
	import RollPicker from './RollPicker.svelte';
	import SystemRoll from './SystemRoll.svelte';
	import { modes, rollTitle, mediumName, profileName, pitch, newRoll } from './rolls.js';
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
		system = false,
		direct = false,
		original,
		profiles,
		onapply,
		ondone,
		busy = false
	}: {
		initial: LabelProfile;
		system?: boolean;
		direct?: boolean;
		original?: LabelRoll;
		profiles: LabelProfile[];
		onapply?: (p: LabelProfile, sense: boolean) => void;
		ondone: () => void;
		busy?: boolean;
	} = $props();
	const current = sessionGuard();
	let driverRoll = $state<SystemRoll>();
	const driverProfile = $derived(driverRoll?.profile());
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
	let profileRevision = $state(0);
	let geometryRevision = $state(0);
	let basis = untrack(() => ({ ...initial }));
	function suggestedName(p: LabelProfile) {
		return p.name === mediumName(p.width_mm, p.height_mm, p.mode) || p.name === profileName(p)
			? p.name
			: '';
	}
	let suggested = untrack(() => suggestedName(initial));
	function controlsGeometry(key: (typeof fields)[number][0]) {
		return key === 'width_mm' || key === 'height_mm' || key === 'q_gap';
	}
	function resetGeometry() {
		const { width_mm, height_mm, q_gap, mode, dpi } = profile;
		const fresh = newRoll(width_mm, height_mm, q_gap, mode, dpi);
		if (
			!fresh ||
			(width_mm === basis.width_mm &&
				height_mm === basis.height_mm &&
				q_gap === basis.q_gap &&
				mode === basis.mode &&
				dpi === basis.dpi)
		)
			return;
		base = null;
		basis = fresh;
		if (!profile.name.trim() || profile.name === suggested) {
			suggested = onapply ? fresh.name : profileName(fresh);
			profile.name = suggested;
		}
		if (onapply) profile.id = fresh.id;
		profile.window_mm = fresh.window_mm;
		profile.q_length = fresh.q_length;
		profile.x_shift = profile.y_shift = 0;
		profile.calibrated = '';
		geometryRevision++;
	}
	function change(key: (typeof fields)[number][0], v: number | null) {
		profile[key] = v ?? NaN;
		if (controlsGeometry(key)) resetGeometry();
		else if (v !== null) profile.calibrated = '';
	}
	function fill(p: LabelProfile) {
		profileRevision++;
		basis = { ...p };
		error = '';
		if (onapply) {
			suggested = suggestedName(p);
			profile = { ...p };
			return;
		}
		const name = profile.name.trim() && profile.name !== suggested ? profile.name : '';
		suggested = profileName(p);
		profile = { ...p, id: profile.id, name: name || suggested };
	}
	const valid = $derived(
		(!direct || profile.dpi === 300) &&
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
		if (!current() || busy || saving) return;
		if (system) {
			if (driverProfile) onapply?.(driverProfile, false);
			return;
		}
		if (!valid) return;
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
	{#if system}
		<SystemRoll bind:this={driverRoll} {initial} {profiles} disabled={busy} />
	{:else}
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
				items={profiles.map((p, value) => ({
					value,
					label: rollTitle(p) + ' · ' + p.dpi + ' dpi',
					disabled: direct && p.dpi !== 300
				}))}
				bind:value={() => base, copy}
			/>
			<TextInput label="Название рулона" maxlength={120} bind:value={profile.name} />
			<Select
				label="Режим"
				items={modes}
				bind:value={
					() => profile.mode,
					(v) => {
						if (v) {
							profile.mode = v;
							resetGeometry();
						}
					}
				}
			/>
			<Select
				label="Разрешение"
				disabled={direct}
				hint={direct ? 'Для GoDEX GE330 — 300 dpi' : undefined}
				items={[203, 300, 600].map((value) => ({ value, label: value + ' dpi' }))}
				bind:value={
					() => profile.dpi,
					(v) => {
						if (v) {
							profile.dpi = v;
							resetGeometry();
						}
					}
				}
			/>
		</div>
		{#key profileRevision}
			<div class="lbl-grid">
				{#each fields as [k, label, min, max, integer] (controlsGeometry(k) ? k : k + geometryRevision)}
					<NumberField
						{label}
						{min}
						{max}
						{integer}
						value={profile[k]}
						onchange={(v) => change(k, v)}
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
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	<div class="lbl-row">
		<Button
			type="submit"
			variant="primary"
			busy={saving || busy}
			disabled={system ? !driverProfile : !valid}
			>{onapply ? 'Применить рулон' : 'Сохранить профиль'}</Button
		>
		<Button onclick={ondone} disabled={busy || saving}>Закрыть</Button>
	</div>
</form>
