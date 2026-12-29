<script lang="ts">
	import type { LabelPrinter } from '$api/LabelPrinter';
	import type { LabelProfile } from '$api/LabelProfile';
	import type { Measurement } from '$api/Measurement';
	import { measureLabelPhoto } from '#lib/api/labels.js';
	import { photoAccept, validatePhoto } from './images.js';
	import { formatMm } from '#lib/print/settings.svelte.js';
	import { angles } from './forms.js';
	import Select from '#lib/ui/Select.svelte';
	import Button from '#lib/ui/Button.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { failure, versionOf } from './printers.svelte.js';
	let { printer, onapply }: { printer: LabelPrinter; onapply: (p: LabelProfile) => void } =
		$props();
	let file = $state.raw<File | null>(null),
		result = $state.raw<Measurement | null>(null);
	let src = $state(''),
		rotate = $state(0),
		busy = $state(false),
		error = $state('');
	const p = $derived(printer.profile);
	$effect(() => {
		if (!file) return;
		const url = URL.createObjectURL(file);
		src = url;
		return () => URL.revokeObjectURL(url);
	});
	async function measure() {
		if (!file || busy) return;
		busy = true;
		error = '';
		result = null;
		try {
			validatePhoto(file);
			result = await measureLabelPhoto(versionOf(printer), rotate, file);
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
	function apply() {
		if (!result) return;
		const { window_mm, x_shift, y_shift } = result;
		onapply({ ...p, window_mm, x_shift, y_shift });
	}
	const dots = (n: number | null) => (n === null ? '—' : formatMm(Math.round(n * 10) / 10));
</script>

<div class="lbl-flow">
	<div>
		Снимите сверху несколько отпечатанных проб на жёлтой подложке. Оставьте видимыми все края белой
		этикетки и чёрной рамки.
	</div>
	<div class="lbl-grid">
		<FileDrop
			accept={photoAccept}
			multiple={false}
			label="Фотография проб"
			disabled={busy}
			onfiles={(list) => {
				file = list[0] ?? null;
				result = null;
			}}
		>
			<div class="lbl-muted">
				PNG или JPEG, до 16 мегапикселей и 10 МБ. Снимок используется только для измерения.
			</div>
			{#if src}<img
					{src}
					alt="Выбранные пробы"
					style:transform={'rotate(-' + rotate + 'deg)'}
				/>{/if}
		</FileDrop>
		<div class="lbl-flow">
			<Select
				label="Поворот фото против часовой стрелки"
				items={angles}
				disabled={busy}
				bind:value={
					() => rotate,
					(v) => {
						rotate = v ?? 0;
						result = null;
					}
				}
			/>
			<Button disabled={!file} {busy} onclick={() => void measure()}>Измерить смещение</Button>
		</div>
	</div>
	{#if error}<Callout tone="warning">{error}</Callout>{/if}
	{#if result}
		<h3>Измерения, точки</h3>
		{#each result.probes as probe, i (i)}
			<div>
				Проба {i + 1} · X {dots(probe.dx)} · Y {dots(probe.dy)}
				<span class="lbl-muted"
					>Края слева, справа, сверху, снизу — {[probe.left, probe.right, probe.top, probe.bottom]
						.map(dots)
						.join(' / ')}</span
				>
			</div>
		{/each}
		<Callout tone="info">
			Окно {p.window_mm} → {result.window_mm} мм. Сдвиг X {p.x_shift} → {result.x_shift}, Y {p.y_shift}
			→ {result.y_shift} точек.
		</Callout>
		<div><Button onclick={apply}>Применить поправки</Button></div>
	{/if}
</div>

<style>
	img {
		display: block;
		margin: auto;
		inline-size: 10rem;
		block-size: 10rem;
		max-inline-size: 100%;
		object-fit: contain;
	}
</style>
