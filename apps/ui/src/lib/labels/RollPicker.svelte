<script lang="ts">
	import Ruler from '@lucide/svelte/icons/ruler';
	import type { LabelProfile } from '$api/LabelProfile';
	import type { LabelMode } from '$api/LabelMode';
	import Button from '#lib/ui/Button.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { formatMm } from '#lib/print/settings.svelte.js';
	import NumberField from './NumberField.svelte';
	import { frequent, modes, newRoll, pitch, sizes, sizesFor, sizeText } from './rolls.js';

	let {
		initial,
		onpick,
		onblank,
		compact = false,
		setup = false,
		disabled = false
	}: {
		initial: LabelProfile;
		onpick: (p: LabelProfile) => void;
		onblank?: (p: LabelProfile) => void;
		compact?: boolean;
		setup?: boolean;
		disabled?: boolean;
	} = $props();
	const groups = [
		['Частые', 0, 0],
		['До 40', 0, 40],
		['40–59', 40, 60],
		['60–99', 60, 100],
		['От 100', 100, 106]
	] as const;
	let group = $state(0),
		query = $state(''),
		open = $state(false);
	let w = $state(0),
		h = $state(0),
		gap = $state(0),
		mode = $state<LabelMode>('D');
	let paperEdit = $state(0),
		gapEdit = $state(0);
	const matches = $derived.by(() => {
		if (query.trim()) return sizesFor(query);
		if (group === 0) return frequent;
		const [, min, max] = groups[group]!;
		return sizes.filter(([width]) => width >= min && width < max);
	});
	const roll = $derived(newRoll(w, h, gap, mode, initial.dpi));
	const unchanged = $derived(
		w === initial.width_mm &&
			h === initial.height_mm &&
			gap === initial.q_gap &&
			mode === initial.mode
	);

	function show() {
		w = initial.width_mm;
		h = initial.height_mm;
		gap = initial.q_gap;
		mode = initial.mode;
		group = 0;
		query = '';
		open = true;
	}
	function use(callback: (p: LabelProfile) => void) {
		if (!roll) return;
		open = false;
		callback(unchanged ? { ...initial } : roll);
	}
</script>

<Button
	icon={Ruler}
	variant={compact ? 'ghost' : 'secondary'}
	aria-label="Размеры этикеток"
	title="Размеры этикеток"
	{disabled}
	onclick={show}
	>{#if !compact}Размеры этикеток{/if}</Button
>
<Dialog bind:open title="Размер этикетки и зазор" icon={Ruler} size="xl">
	<div class="mw-labels picker">
		<section class="lbl-flow browse" aria-label="Каталог размеров">
			<div class="lbl-row lbl-between">
				<h2>Типовые размеры</h2>
				<span class="lbl-muted">{sizes.length} вариантов</span>
			</div>
			<TextInput
				type="search"
				placeholder="Ширина или размер, например 58 × 40"
				ariaLabel="Поиск размера"
				bind:value={query}
			/>
			<div class="groups" role="group" aria-label="Ширина рулона в миллиметрах">
				{#each groups as [title], i (title)}
					<button
						type="button"
						aria-pressed={!query.trim() && group === i}
						onclick={() => {
							group = i;
							query = '';
						}}>{title}</button
					>
				{/each}
			</div>
			{#key group + ':' + query}
				<div class="sizes" role="group" aria-label="Ширина и высота этикетки">
					{#each matches as [width, height] (width + 'x' + height)}
						<button
							type="button"
							aria-label={sizeText(width, height)}
							aria-pressed={width === w && height === h}
							onclick={() => {
								w = width;
								h = height;
								paperEdit++;
							}}
						>
							<span
								class="shape"
								aria-hidden="true"
								style:--w={Math.max(0.27, width / Math.max(width, height))}
								style:--h={Math.max(0.27, height / Math.max(width, height))}
							></span>
							<span>{width} × {height}</span>
						</button>
					{:else}
						<div class="empty lbl-muted">
							Такого размера в списке нет. Введите ширину и высоту вручную.
						</div>
					{/each}
				</div>
			{/key}
		</section>
		<section class="lbl-flow chosen" aria-label="Параметры ленты">
			{#if roll}
				<div class="tape">
					<div
						class="backing"
						aria-hidden="true"
						style:--gap={gap ? Math.max(4, Math.min(18, gap * 3)) + 'px' : '0px'}
						style:--label={Math.max(14, Math.min(78, (108 * h) / w)) + 'px'}
						style:--across={Math.max(16, Math.min(108, (78 * w) / h)) + 'px'}
					>
						<div class="label"></div>
						<div class="space"></div>
						<div class="label next"></div>
					</div>
					<div class="summary">
						<span>{sizeText(w, h)}</span>
						<strong>Шаг подачи {formatMm(pitch(roll))} мм</strong>
						<span class="lbl-muted"
							>{gap ? formatMm(h) + ' мм + ' + gap + ' мм зазора' : 'Лента без зазора'}</span
						>
						{#if h !== roll.q_length}<span class="lbl-muted"
								>Длина в команде {roll.q_length} мм</span
							>{/if}
					</div>
				</div>
			{:else}
				<div class="tape lbl-muted">Укажите ширину, высоту и зазор в миллиметрах.</div>
			{/if}
			<div class="pair">
				{#key paperEdit}
					<NumberField
						label="Ширина, мм"
						value={w}
						min={5}
						max={105.7}
						onchange={(v) => (w = v ?? NaN)}
					/>
					<NumberField
						label="Высота, мм"
						value={h}
						min={5}
						max={200}
						onchange={(v) => (h = v ?? NaN)}
					/>
				{/key}
			</div>
			<div class="gap">
				{#key gapEdit}
					<NumberField
						label="Зазор, мм"
						value={gap}
						min={0}
						max={30}
						integer
						onchange={(v) => (gap = v ?? NaN)}
					/>
				{/key}
				<div class="options">
					{#each [0, 2, 3] as value (value)}
						<button
							type="button"
							aria-pressed={gap === value}
							onclick={() => {
								gap = value;
								gapEdit++;
							}}>{value} мм</button
						>
					{/each}
				</div>
			</div>
			<div class="lbl-muted">
				Измерьте просвет между наклейками по ходу ленты. Для сплошной ленты укажите 0.
			</div>
			<Select
				label="Режим"
				items={modes}
				bind:value={
					() => mode,
					(v) => {
						if (v) mode = v;
					}
				}
			/>
			{#if w < 30}
				<div class="lbl-muted">
					Для узких этикеток проверьте ширину подложки и положение датчика. Макет рассчитан на один
					ряд.
				</div>
			{/if}
			<div class="lbl-muted">
				{setup
					? 'Размер попадёт в форму настройки. Проверьте значения перед сохранением.'
					: 'Откроется предпросмотр. Настройки принтера останутся прежними.'}
			</div>
		</section>
	</div>
	{#snippet footer()}
		{#if onblank}
			{@const blank = onblank}
			<Button disabled={!roll} onclick={() => use(blank)}>Пустой макет</Button>
		{:else}
			<Button variant="ghost" onclick={() => (open = false)}>Отмена</Button>
		{/if}
		<Button variant="primary" disabled={!roll} onclick={() => use(onpick)}
			>{onblank ? 'Для быстрой печати' : setup ? 'Подставить в форму' : 'Выбрать размер'}</Button
		>
	{/snippet}
</Dialog>

<style>
	.picker {
		display: grid;
		grid-template-columns: minmax(0, 1.2fr) minmax(19rem, 1fr);
	}
	.browse,
	.chosen {
		padding: var(--space-4);
	}
	.chosen {
		background: var(--surface-2);
		border-inline-start: 1px solid var(--border);
	}
	.groups,
	.options {
		display: flex;
		gap: var(--space-1);
		flex-wrap: wrap;
	}
	button {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-2);
		font: inherit;
		color: var(--text);
		border-radius: var(--radius-md);
		background: var(--surface);
		border: 1px solid var(--border);
		cursor: pointer;
		font-variant-numeric: tabular-nums;
	}
	.groups button,
	.options button {
		font-size: var(--text-sm);
		padding-inline: var(--space-2);
		min-height: var(--control-md);
	}
	.groups button {
		border-color: transparent;
		background: var(--surface-2);
		flex-grow: 1;
	}
	button:hover {
		border-color: var(--accent);
	}
	button[aria-pressed='true'] {
		color: var(--accent-text);
		background: var(--accent-soft);
		border-color: var(--accent);
		font-weight: 600;
	}
	.sizes {
		display: grid;
		align-content: start;
		grid-template-columns: repeat(auto-fit, minmax(min(7.4rem, 100%), 1fr));
		gap: var(--space-2);
		max-height: 19rem;
		overflow: auto;
		overscroll-behavior: contain;
		padding: var(--space-1);
		margin: calc(-1 * var(--space-1));
	}
	.sizes button {
		min-height: 3.75rem;
		min-width: 0;
		flex-direction: column;
		gap: var(--space-1);
	}
	.shape {
		width: calc(1.1rem * var(--w));
		height: calc(1.1rem * var(--h));
		background: var(--surface-2);
		border: 1px solid var(--text-3);
		border-radius: 2px;
	}
	[aria-pressed='true'] .shape {
		background: var(--accent);
		border-color: var(--accent);
	}
	.empty {
		grid-column: 1/-1;
		padding: var(--space-2);
	}
	.tape {
		min-height: 7rem;
		display: flex;
		align-items: center;
		gap: var(--space-3);
		justify-content: center;
	}
	.backing {
		width: calc(var(--across) + 2 * var(--space-2));
		flex: none;
		padding: 0 var(--space-2);
		border-inline: 1px solid var(--border);
		background: var(--border);
	}
	.label {
		height: var(--label);
		display: grid;
		place-items: center;
		background: var(--surface);
		border-radius: var(--radius-sm);
		color: var(--text-2);
		font-size: var(--text-sm);
		text-align: center;
	}
	.space {
		height: var(--gap);
		background: var(--accent-soft);
		border-inline: 2px solid var(--accent);
	}
	.next {
		height: 1.25rem;
		border-bottom-left-radius: 0;
		border-bottom-right-radius: 0;
	}
	.summary {
		display: grid;
		gap: var(--space-1);
	}
	.pair {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
	}
	.gap {
		display: grid;
		grid-template-columns: minmax(5rem, 1fr) auto;
		align-items: start;
		gap: var(--space-3);
	}
	.options {
		align-self: end;
		flex-wrap: nowrap;
	}
	:global([data-width='xs']) .picker,
	:global([data-width='sm']) .picker {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .chosen,
	:global([data-width='sm']) .chosen {
		border-inline-start: 0;
		border-top: 1px solid var(--border);
	}
	:global([data-width='xs']) .sizes,
	:global([data-width='sm']) .sizes {
		max-height: 10rem;
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	:global([data-width='xs']) .sizes button {
		font-size: var(--text-sm);
		min-height: var(--control-lg);
	}
</style>
