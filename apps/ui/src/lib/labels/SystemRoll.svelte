<script lang="ts">
	import { untrack } from 'svelte';
	import type { LabelProfile } from '$api/LabelProfile';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import NumberField from './NumberField.svelte';
	import { newRoll, sizeText } from './rolls.js';

	let {
		initial,
		profiles,
		disabled = false
	}: {
		initial?: LabelProfile;
		profiles: LabelProfile[];
		disabled?: boolean;
	} = $props();

	const start = untrack(() => initial);
	let base = $state.raw(start);
	let width = $state<number | null>(start?.width_mm ?? null);
	let height = $state<number | null>(start?.height_mm ?? null);
	let dpi = $state<number | null>(start?.dpi ?? null);
	let x = $state<number | null>(start?.x_shift ?? 0);
	let y = $state<number | null>(start?.y_shift ?? 0);
	let preset = $state<number | null>(null);
	let revision = $state(0);
	let shifts = $state(0);
	function copy(index: number | null) {
		if (index === null) return;
		preset = index;
		base = profiles[index]!;
		width = base.width_mm;
		height = base.height_mm;
		dpi = base.dpi;
		x = base.x_shift;
		y = base.y_shift;
		revision++;
	}
	function resetOffsets() {
		preset = null;
		x = y = 0;
		shifts++;
	}

	export function profile(): LabelProfile | null {
		if (!width || !height || !dpi || x === null || y === null) return null;
		const resized =
			!base || base.width_mm !== width || base.height_mm !== height || base.dpi !== dpi;
		const roll = resized ? newRoll(width, height, base?.q_gap ?? 0, base?.mode ?? 'D', dpi) : base;
		if (!roll) return null;
		return {
			...roll,
			name: resized ? sizeText(width, height) : roll.name,
			x_shift: x,
			y_shift: y,
			darkness: null,
			speed: null,
			calibrated: ''
		};
	}
</script>

<div class="lbl-flow">
	<div class="lbl-muted">
		Выберите профиль или измерьте одну наклейку без подложки и зазора. В настройках печати
		компьютера задайте такой же размер бумаги и масштаб 100 %.
	</div>
	{#key revision}
		<div class="lbl-grid">
			<NumberField
				label="Ширина, мм"
				value={width}
				min={5}
				max={105.7}
				optional={!initial}
				hint="Поперёк ленты"
				{disabled}
				onchange={(v) => {
					width = v;
					resetOffsets();
				}}
			/>
			<NumberField
				label="Высота, мм"
				value={height}
				min={5}
				max={200}
				optional={!initial}
				hint="По ходу подачи"
				{disabled}
				onchange={(v) => {
					height = v;
					resetOffsets();
				}}
			/>
			<Select
				label="Взять из профиля"
				placeholder="Выберите рулон"
				items={profiles.map((p, value) => ({ value, label: p.name + ' · ' + p.dpi + ' dpi' }))}
				{disabled}
				bind:value={() => preset, copy}
			/>
		</div>
		{#key shifts}
			{#if initial || base?.x_shift || base?.y_shift}
				<details open={!!x || !!y}>
					<summary>Сдвиг отпечатка</summary>
					<div class="lbl-grid">
						<NumberField
							label="Сдвиг X, точек"
							integer
							min={-200}
							max={200}
							value={x}
							{disabled}
							onchange={(v) => (x = v)}
						/>
						<NumberField
							label="Сдвиг Y, точек"
							integer
							min={-200}
							max={200}
							value={y}
							{disabled}
							onchange={(v) => (y = v)}
						/>
					</div>
				</details>
			{/if}
		{/key}
	{/key}
	<div>
		<div class="lbl-sub">Разрешение принтера</div>
		<SegmentedControl
			label="Разрешение принтера"
			options={[203, 300, 600].map((value) => ({ value, label: value + ' dpi' }))}
			{disabled}
			required
			hint="Сверьте dpi со свойствами принтера. У NIIMBOT B1 Pro разрешение 300 dpi, ширина печати до 48 мм."
			bind:value={
				() => dpi,
				(v) => {
					if (dpi !== v) {
						dpi = v;
						resetOffsets();
					}
				}
			}
		/>
	</div>
</div>

<style>
	summary {
		cursor: pointer;
		color: var(--accent-text);
		font-size: var(--text-sm);
	}
</style>
