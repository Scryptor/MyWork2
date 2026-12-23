<script lang="ts">
	import type { DiagnosticSeries } from '$api/DiagnosticSeries';
	import Table from '@lucide/svelte/icons/table';
	import { ru } from '#lib/i18n/ru.js';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Slice from './Slice.svelte';
	import { channelName, elapsed, extent, nearest, reading, seriesSegments } from './chart.js';

	let {
		before = null,
		after = null,
		describe = false
	}: {
		before?: DiagnosticSeries | null;
		after?: DiagnosticSeries | null;
		describe?: boolean;
	} = $props();
	const t = ru.pcDiagnostics;
	const traces = $derived.by(() => {
		const rows = [];
		if (before) rows.push({ series: before, initial: true, title: t.before });
		if (after) rows.push({ series: after, initial: false, title: t.after });
		return rows;
	});
	const channel = $derived((after ?? before)?.channel);
	const axes = $derived(
		extent(
			traces.map(({ series }) => ({ points: series.points, duration: series.channel.duration_ms }))
		)
	);
	const height = 160;
	let width = $state(0);
	let ms = $state<number | null>(null);
	let expanded = $state(false);
	const size = $derived(width || 600);
	const x = (value: number) => (value / axes.duration) * 100;
	const y = (value: number) => ((axes.high - value) / (axes.high - axes.low)) * 100;
	const ticks = $derived(axes.ticks);
	const curves = $derived.by(() =>
		traces.map((row) => {
			const { points, channel } = row.series;
			const segments = seriesSegments(points, axes.duration, size);
			const d = segments
				.map((line) => {
					const coords = line.map(
						(p) =>
							((x(p.ms) * size) / 100).toFixed(2) + ',' + ((y(p.value) * height) / 100).toFixed(2)
					);
					return 'M' + coords.join('L') + (line.length === 1 ? 'h0.1' : '');
				})
				.join(' ');
			return { ...row, d, peak: points.find((p) => p.value !== null && p.value === channel.max) };
		})
	);
	const phases = $derived(
		traces.filter(
			({ series }, index) =>
				!index || JSON.stringify(series.phases) !== JSON.stringify(traces[0]!.series.phases)
		)
	);
	function locate(e: PointerEvent & { currentTarget: HTMLInputElement }) {
		const box = e.currentTarget.getBoundingClientRect();
		if (box.width)
			ms = Math.max(
				0,
				Math.min(axes.duration, Math.round(((e.clientX - box.left) * axes.duration) / box.width))
			);
	}
	function move(e: KeyboardEvent) {
		if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
			e.preventDefault();
			const delta = e.key === 'ArrowLeft' ? -1000 : 1000;
			ms = Math.max(0, Math.min(axes.duration, (ms ?? 0) + delta));
		}
	}
</script>

{#if channel}
	<div class="chart">
		<div class="legend">
			{#each traces as { series, initial, title } (initial)}
				<span class:initial
					><i></i>{title}{#if describe}
						· {channelName(series.channel)}{/if}
					<strong class="num">{reading(series.channel.max, series.channel.unit)}</strong></span
				>
			{/each}
		</div>
		{#if traces.some((row) => row.series.channel.valid > 0)}
			<div class="graph">
				<div class="axis num" aria-hidden="true">
					{#each ticks as value, i (i)}<span>{value}</span>{/each}
				</div>
				<div class="field" bind:clientWidth={width}>
					<svg
						viewBox="0 0 {size} {height}"
						preserveAspectRatio="none"
						role="img"
						aria-label="{channel.label}, {channel.unit} · {elapsed(axes.duration)}"
					>
						{#each ticks as value, i (value)}
							{@const position = (height * i) / (ticks.length - 1)}
							<line x1="0" x2={size} y1={position} y2={position} />
						{/each}
						{#each phases as row, index (row.initial)}
							{#each row.series.phases as phase, n (n)}
								{@const left = (x(phase.start_ms) * size) / 100}
								{@const right = (x(phase.end_ms) * size) / 100}
								{#if index === 0 && n % 2 === 1}
									<rect x={left} y="0" width={Math.max(0, right - left)} {height} />
								{/if}
								{#if n > 0}
									<line x1={left} x2={left} y1="0" y2={height} class="division" />
								{/if}
								<line
									x1={left + 1}
									x2={Math.max(left + 1, right - 1)}
									y1={index * 4}
									y2={index * 4}
									class="phase"
									class:initial={row.initial}
									class:unfinished={!phase.completed}
								/>
							{/each}
						{/each}
						{#each curves as row (row.initial)}
							{#if row.d}<path d={row.d} class:initial={row.initial} />{/if}
							{#if row.peak && row.peak.value !== null}
								<circle
									class:initial={row.initial}
									cx={(x(row.peak.ms) * size) / 100}
									cy={(y(row.peak.value) * height) / 100}
									r="4.5"
								/>
							{/if}
						{/each}
						{#if ms !== null}
							<line
								class="cursor"
								x1={(x(ms) * size) / 100}
								x2={(x(ms) * size) / 100}
								y1="0"
								y2={height}
							/>
						{/if}
					</svg>
					<input
						type="range"
						min="0"
						max={axes.duration}
						step="1"
						value={ms ?? 0}
						aria-label="Время на графике"
						aria-valuetext={elapsed(ms ?? 0)}
						oninput={(e) => (ms = e.currentTarget.valueAsNumber)}
						onfocus={() => (ms ??= 0)}
						onpointermove={locate}
						onpointerdown={locate}
						onkeydown={move}
					/>
				</div>
				<div class="time num" aria-hidden="true">
					<span>00:00</span><span>{elapsed(Math.round(axes.duration / 2))}</span><span
						>{elapsed(axes.duration)}</span
					>
				</div>
			</div>
			{#if ms !== null}
				<div class="cursor-values num">
					{#each traces as { series, title, initial } (initial)}
						{@const point = nearest(series.points, ms)}
						<span
							>{title} · {point ? elapsed(point.ms) : '—'}
							<strong
								>{!point
									? '—'
									: point.value === null
										? t.gap
										: reading(point.value, series.channel.unit, false, true)}</strong
							></span
						>
					{/each}
				</div>
			{/if}
		{:else}
			<p>Датчик не вернул ни одного значения.</p>
		{/if}
		{#each phases as row (row.initial)}
			{#if row.series.phases.length}
				<div class="phases">
					{#if phases.length > 1}<b>{row.title}</b>{/if}
					{#each row.series.phases as p, n (n)}
						<span class:warning={!p.completed}
							>{p.label} · {elapsed(p.start_ms)}–{elapsed(p.end_ms)}{p.completed
								? ''
								: ' · не завершена'}</span
						>
					{/each}
				</div>
			{/if}
		{/each}
		<div class="stats">
			{#each traces as { series, initial, title } (initial)}
				{@const c = series.channel}
				<section>
					<strong>{title} · {c.device}</strong>
					<span>{c.source} · от начала осмотра {elapsed(c.start_ms)}</span>
					<span
						>Минимум {reading(c.min, c.unit)} · среднее {reading(c.mean, c.unit)} · пик {reading(
							c.max,
							c.unit
						)}</span
					>
					<span
						>Значений {c.valid} · пропусков {c.gaps} · длительность {elapsed(c.duration_ms)}</span
					>
				</section>
			{/each}
		</div>
		<Disclosure title="Точные значения" icon={Table} inset bind:expanded>
			{#if expanded}
				<div class="stats">
					{#each traces as { series, initial, title } (initial)}
						<section aria-label={title}>
							<strong>{title} · {series.channel.label}</strong>
							<Slice rows={series.points}>
								{#snippet children(point)}
									<div class="point num">
										<span>{elapsed(point.ms)}</span><b
											>{point.value === null
												? t.gap
												: reading(point.value, series.channel.unit, false, true)}</b
										>
									</div>
								{/snippet}
							</Slice>
						</section>
					{/each}
				</div>
			{/if}
		</Disclosure>
	</div>
{/if}

<style>
	.chart,
	.stats section {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.legend,
	.phases,
	.cursor-values,
	.time,
	.point {
		display: flex;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		flex-wrap: wrap;
	}
	.legend span {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		max-width: 100%;
	}
	.legend strong,
	.legend i {
		flex-shrink: 0;
	}
	.legend i {
		width: var(--space-5);
		border-top: 3px solid var(--chart-1);
	}
	.initial i {
		border-top: 3px dashed var(--chart-2);
	}
	.graph {
		display: grid;
		grid-template-columns: fit-content(45%) minmax(0, 1fr);
		gap: var(--space-1) var(--space-2);
		padding-top: var(--space-2);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.axis {
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		align-items: flex-end;
		line-height: 1;
		margin-block: -0.5em;
	}
	.field {
		position: relative;
		min-width: 0;
		height: 10rem;
	}
	svg,
	input {
		position: absolute;
		inset: 0;
		display: block;
		width: 100%;
		height: 100%;
		margin: 0;
	}
	input {
		cursor: crosshair;
		opacity: 0;
	}
	.field:has(input:focus-visible) {
		outline: 2px solid var(--accent);
		outline-offset: var(--space-1);
	}
	line {
		stroke: var(--border);
		stroke-dasharray: 3 4;
	}
	rect {
		fill: var(--text-2);
		opacity: 0.055;
	}
	line.division {
		stroke: var(--border-strong);
	}
	line.phase {
		stroke: var(--chart-1);
		stroke-width: 3;
		stroke-dasharray: none;
		opacity: 0.5;
	}
	line.unfinished {
		stroke-dasharray: 3 4;
	}
	line.cursor {
		stroke: var(--text-2);
	}
	path {
		stroke: var(--chart-1);
		stroke-linejoin: round;
		stroke-linecap: round;
		stroke-width: 2.2;
		fill: none;
		vector-effect: non-scaling-stroke;
	}
	path.initial,
	line.phase.initial {
		stroke: var(--chart-2);
	}
	path.initial {
		stroke-dasharray: 6 3;
	}
	circle {
		fill: var(--chart-1);
		stroke: var(--surface);
		stroke-width: 1.5;
	}
	circle.initial {
		fill: var(--chart-2);
	}
	.time {
		grid-column: 2;
		justify-content: space-between;
		gap: var(--space-1);
		font-size: var(--text-xs);
	}
	.cursor-values,
	.phases,
	.stats {
		font-size: var(--text-sm);
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
	}
	.warning {
		color: var(--warning-text);
	}
	.cursor-values {
		padding: var(--space-1-5) var(--space-2);
		background: var(--surface-2);
		border-radius: var(--radius-sm);
	}
	.stats {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(15rem, 100%), 1fr));
		gap: var(--space-3);
	}
	.stats section {
		gap: var(--space-1);
		align-content: start;
	}
	.stats strong,
	.cursor-values strong {
		color: var(--text);
	}
	.point {
		justify-content: space-between;
	}
	:global([data-width='xs']) .time span:nth-child(2) {
		display: none;
	}
</style>
