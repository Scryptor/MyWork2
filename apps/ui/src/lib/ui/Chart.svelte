<script lang="ts">
	import { BarChart, LineChart, ScatterChart } from 'echarts/charts';
	import { GridComponent, LegendComponent, TooltipComponent } from 'echarts/components';
	import { init, use, type EChartsType } from 'echarts/core';
	import { LabelLayout } from 'echarts/features';
	import { SVGRenderer } from 'echarts/renderers';
	import { prefs } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { chartOption, type ChartSeries, type ReportTimeline } from './chart.js';

	use([
		BarChart,
		LineChart,
		ScatterChart,
		GridComponent,
		TooltipComponent,
		LegendComponent,
		LabelLayout,
		SVGRenderer
	]);

	let {
		label,
		categories,
		series,
		reportTimeline,
		horizontal = false,
		format,
		height = 280
	}: {
		/** What the chart shows: read aloud in place of the picture. */
		label: string;
		categories: string[];
		series?: ChartSeries[];
		reportTimeline?: ReportTimeline;
		horizontal?: boolean;
		format: (value: number) => string;
		height?: number;
	} = $props();

	let host = $state<HTMLDivElement | null>(null);
	let chart: EChartsType | null = null;

	function token(style: CSSStyleDeclaration, name: string): string {
		return style.getPropertyValue(name).trim();
	}

	$effect(() => {
		if (!host) return;
		const c = init(host, undefined, { renderer: 'svg' });
		chart = c;
		const observer = new ResizeObserver(() => c.resize());
		observer.observe(host);
		return () => {
			observer.disconnect();
			c.dispose();
			chart = null;
		};
	});

	$effect(() => {
		// The resolved theme: the tokens change under the chart, so read them again.
		void prefs.resolvedTheme;
		const input = { categories, series, reportTimeline, horizontal, format };
		if (!chart || !host) return;
		const style = getComputedStyle(host);
		const option = chartOption(
			input,
			{ 1: token(style, '--chart-1'), 2: token(style, '--chart-2'), 3: token(style, '--chart-3') },
			{
				color: token(style, '--text'),
				muted: token(style, '--text-3'),
				grid: token(style, '--border'),
				surface: token(style, '--surface')
			}
		) as { tooltip: Record<string, unknown> };
		option.tooltip = {
			...option.tooltip,
			backgroundColor: token(style, '--surface'),
			borderColor: token(style, '--border-strong')
		};
		chart.setOption(option, true);
	});
</script>

<figure class="chart" style:height="{height}px">
	{#if reportTimeline}
		<figcaption>
			<h2>{label}</h2>
			<div class="timeline-legend">
				<span><i class="profit"></i>{reportTimeline.profit.name}</span>
				<span><i class="costs"></i>{reportTimeline.costs.name}</span>
				<span class="revenue"
					>{reportTimeline.profit.values.some((v) => v < 0)
						? reportTimeline.revenue.name
						: ru.reports.chartRevenueLabels}</span
				>
			</div>
		</figcaption>
	{/if}
	<div class="host" role="img" aria-label={label} bind:this={host}></div>
</figure>

<style>
	.chart {
		display: flex;
		flex-direction: column;
		margin: 0;
		min-width: 0;
	}
	.host {
		width: 100%;
		flex: 1;
		min-height: 0;
	}
	figcaption {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-2) var(--space-4);
	}
	h2 {
		margin: 0;
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.timeline-legend {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--space-1) var(--space-4);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.timeline-legend span {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
	}
	.timeline-legend i {
		width: var(--space-2);
		height: var(--space-2);
		border-radius: var(--radius-xs);
	}
	.profit {
		background: var(--chart-3);
	}
	.costs {
		background: var(--chart-2);
	}
	.revenue {
		color: var(--accent-text);
	}
</style>
