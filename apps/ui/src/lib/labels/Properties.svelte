<script lang="ts">
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import QrIconField from '#lib/qr/QrIconField.svelte';
	import { angles, codes } from './forms.js';
	import { kindNames, type Layer } from './editor.js';
	import type { LabelDocument } from './document.svelte.js';
	import TextProperties from './TextProperties.svelte';
	import IconPicker from './IconPicker.svelte';
	import NumberField from './NumberField.svelte';
	let { doc, fonts, layer }: { doc: LabelDocument; fonts: Record<string, string>; layer: Layer } =
		$props();
	const iconField = $props.id();
	const geometry = [
		{ key: 'x', label: 'X, мм' },
		{ key: 'y', label: 'Y, мм' },
		{ key: 'w', label: 'Ширина, мм' },
		{ key: 'h', label: 'Высота, мм' }
	] as const;
	const imageFlags = [
		['flip', 'Отразить'],
		['dither', 'Полутона'],
		['invert', 'Негатив'],
		['transparent', 'Прозрачный фон']
	] as const;
	function geometryEdit(key: 'x' | 'y' | 'w' | 'h', n: number | null) {
		if (n === null) return;
		const patch: Partial<Layer> = { [key]: n };
		if (layer.ratio && key === 'w') patch.h = n / layer.ratio;
		if (layer.ratio && key === 'h') patch.w = n * layer.ratio;
		doc.update(patch, key);
	}
	function rotate(n: number) {
		if (Math.abs(n - (layer.turn ?? 0)) % 180 === 0 || !layer.ratio) {
			doc.update({ turn: n });
			return;
		}
		const ratio = 1 / layer.ratio;
		const w = Math.min(layer.h, doc.value.width - layer.x, ratio * (doc.value.height - layer.y));
		doc.update({ turn: n, ratio, w, h: w / ratio });
	}
</script>

<div class="lbl-flow">
	<h3>{kindNames[layer.kind]} · слой {doc.selected + 1}</h3>
	{#if layer.kind === 'text'}
		<TextProperties {doc} {layer} {fonts} />
	{:else if layer.kind === 'icon'}
		<IconPicker value={layer.icon ?? ''} onpick={(icon) => doc.update({ icon })} />
	{:else if layer.kind === 'code'}
		<Select
			label="Тип кода"
			items={codes}
			bind:value={
				() => layer.code ?? 'qr',
				(v) => {
					if (v) doc.update({ code: v });
				}
			}
		/>
		<Textarea
			label="Данные кода"
			bind:value={() => layer.data ?? '', (v) => doc.update({ data: v }, 'data')}
		/>
		{#if (layer.code ?? 'qr') === 'qr'}
			<QrIconField
				target={layer}
				value={layer.qr_icon}
				onbusy={(busy) =>
					busy ? doc.invalidFields.add(iconField) : doc.invalidFields.delete(iconField)}
				onchange={(qr_icon) => doc.update({ qr_icon })}
			/>
		{/if}
	{:else if layer.kind === 'image'}
		<Checkbox
			label="Сохранять пропорции"
			bind:checked={
				() => !!layer.ratio, (on) => doc.update({ ratio: on ? layer.w / layer.h : null })
			}
		/>
		<Select
			label="Поворот картинки"
			items={angles}
			bind:value={
				() => layer.turn ?? 0,
				(v) => {
					if (v !== null) rotate(v);
				}
			}
		/>
		{#each imageFlags as [key, caption] (key)}
			<Checkbox
				label={caption}
				bind:checked={() => !!layer[key], (v) => doc.update({ [key]: v })}
			/>
		{/each}
		<NumberField
			errors={doc.invalidFields}
			label="Порог чёрного"
			value={layer.threshold ?? 145}
			integer
			min={1}
			max={254}
			onchange={(v) => {
				if (v !== null) doc.update({ threshold: v }, 'threshold');
			}}
		/>
	{:else}
		{#if layer.kind === 'rect' || layer.kind === 'ellipse'}
			<Checkbox
				label="Заливка"
				bind:checked={() => !!layer.filled, (on) => doc.update({ filled: on })}
			/>
		{/if}
		{#if !['line', 'tree', 'diamond'].includes(layer.kind) && !layer.filled}
			<NumberField
				errors={doc.invalidFields}
				label="Толщина, мм"
				min={0.05}
				max={5}
				value={layer.stroke ?? 0.2}
				onchange={(v) => {
					if (v !== null) doc.update({ stroke: v }, 'stroke');
				}}
			/>
		{/if}
	{/if}
	<div class="geometry">
		{#each geometry as field (field.key)}
			<NumberField
				errors={doc.invalidFields}
				label={field.label}
				value={layer[field.key]}
				min={field.key === 'x' || field.key === 'y' ? 0 : 0.01}
				max={field.key === 'x' || field.key === 'w' ? doc.value.width : doc.value.height}
				onchange={(n) => geometryEdit(field.key, n)}
			/>
		{/each}
	</div>
	<div class="lbl-muted">
		Отсчёт от верхнего левого угла. Стрелки смещают слой на 0,1 мм, с Shift — на 1 мм.
	</div>
</div>

<style>
	.geometry {
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-2);
	}
</style>
