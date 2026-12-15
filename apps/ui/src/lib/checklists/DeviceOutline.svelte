<script lang="ts">
	import type { ChecklistOutline } from '$api/ChecklistOutline';
	import { shapes } from './contour.js';

	let { outline }: { outline: ChecklistOutline } = $props();
	const id = $props.id();
	const [w, h, r] = $derived(shapes[outline]);
</script>

<svg
	viewBox="0 0 {w} {h}"
	aria-hidden="true"
	fill="none"
	stroke="currentColor"
	stroke-width="1.5"
	stroke-linecap="round"
	stroke-linejoin="round"
>
	<rect width={w} height={h} rx={r} fill="var(--surface-2)" stroke="none" />
	<g class="details">
		{#if outline === 'phone' || outline === 'tablet'}
			{@const inset = outline === 'phone' ? 7 : 12}
			<rect x={inset} y={inset} width={w - inset * 2} height={h - inset * 2} rx={r - inset} />
			{#if outline === 'phone'}
				<rect x="68" y="13" width="38" height="10" rx="5" />
				<circle cx="98" cy="18" r="2" fill="currentColor" stroke="none" />
				<path d="M75 18h14 M3 66v13m0 14v23m0 8v23 M171 100v37" />
			{:else}
				<circle cx={w / 2} cy="6" r="2" />
				<path d="M232 46h6m-6 6h6" />
			{/if}
			<path d="M{w / 2 - 24} {h - inset - 8}h48" stroke-width="2.7" />
			<path
				class="fine"
				d="M{w * 0.25} {h * 0.4}l{w * 0.31} {-w * 0.31}m{-w * 0.16} {w * 0.23}l{w * 0.14} {-w *
					0.14}"
			/>
		{:else if outline === 'laptop'}
			<path d="M54 1v10q0 3 3 3h306q3 0 3-3V1 M64 6h292" />
			<rect x="29" y="29" width="362" height="127" rx="7" />
			<g class="fine">
				{#each [0, 1, 2, 3, 4, 5] as row (row)}
					{@const start = [36, 36, 45, 50, 58, 36][row]!}
					{@const count = [15, 14, 13, 13, 12, 15][row]!}
					{@const y = 35 + row * 19}
					{#each Array(count).keys() as col (col)}
						{#if row !== 5 || col < 4 || col > 9}
							{@const x = col === 0 ? 36 : start + col * 23.4}
							{@const width = col === 0 ? start - 16 : col === count - 1 ? 384 - x : 20}
							<rect {x} {y} {width} height={row === 0 ? 11 : 15} rx="2.5" />
						{/if}
					{/each}
				{/each}
				<rect x="129.6" y="130" width="137" height="15" rx="2.5" />
			</g>
			<rect x="141" y="168" width="138" height="73" rx="6" />
			<path d="M172 253l5-4h66l5 4" />
		{:else if outline === 'speaker'}
			<defs>
				<pattern
					id="{id}-mesh"
					width="9.6"
					height="8"
					patternUnits="userSpaceOnUse"
					stroke="none"
					fill="currentColor"
				>
					<circle cx="2.4" cy="2" r="1" />
					<circle cx="7.2" cy="6" r="1" />
				</pattern>
				<clipPath id="{id}-weave"><rect x="34" y="1" width="412" height="198" /></clipPath>
			</defs>
			<rect
				x="3"
				y="4"
				width="474"
				height="192"
				rx="61"
				fill="url(#{id}-mesh)"
				clip-path="url(#{id}-weave)"
				stroke="none"
				opacity=".62"
			/>
			<path d="M33 8V192 M447 8V192" stroke-width="1.7" />
			<rect
				x="95"
				y="73"
				width="290"
				height="54"
				rx="27"
				fill="var(--surface-2)"
				stroke-width="1.9"
			/>
			<path d="M153 81V119 M211 81V119 M269 81V119 M327 81V119" />
			<path
				d="M124 87v12 M117 91a11.5 11.5 0 1 0 14 0 M172 100h20 M233 87l18 13-18 13z M287 100h22 M298 89v22 M347 92l17 16-9 7V85l9 7-17 16"
				stroke-width="2.3"
				stroke="var(--text-2)"
			/>
		{:else if outline === 'desktop'}
			<rect x="38" y="57" width="100" height="194" rx="10" />
			{#each [107, 201] as y (y)}
				{#each [12, 23, 34, 45] as radius (radius)}
					<circle cx="88" cy={y} r={radius} />
				{/each}
			{/each}
			<path d="M88 57v194 M38 107h100 M38 201h100 M23 297v8 M18 300a8 8 0 1 0 10 0" />
		{:else if outline === 'console'}
			<path d="M34 1V293 M62 235v14 M56 239a11 11 0 1 0 12 0" />
			{#each Array(23).keys() as i (i)}
				<path d="M198 {37 + 10 * i}h131" class="fine" />
			{/each}
		{:else if outline === 'display'}
			<rect x="10" y="10" width="410" height="199" rx="6" />
			<path d="M201 220h28 M67 193l94-94m-35 60l18-18" class="fine" />
			<circle cx="401" cy="220" r="2.5" />
		{:else if outline === 'watch'}
			<rect x="10" y="10" width="210" height="234" rx="51" />
			<circle cx="115" cy="127" r="84" />
			{#each Array(12).keys() as i (i)}
				<path
					transform="rotate({30 * i} 115 127)"
					d="M115 53v7"
					stroke-width={i % 3 === 0 ? 3 : 1.5}
				/>
			{/each}
			<path d="M75 103l40 24 48-38" stroke-width="4" />
			<circle cx="115" cy="127" r="4" fill="var(--surface-2)" />
			<path d="M226 81v26m0 29v40M67 5h96M67 249h96" />
		{:else if outline === 'headphones'}
			<path d="M1 103h318M126 103q4-9 16-9h36q12 0 16 9" />
			{#each [false, true] as right (right)}
				<g transform={right ? 'translate(320 0) scale(-1 1)' : undefined}>
					<path
						d="M81 183V99C68 93 58 80 59 64C60 45 74 34 95 35C118 35 132 45 132 63C132 80 117 86 103 86V183a11 11 0 0 1-22 0Z"
						fill="var(--surface-2)"
					/>
					<ellipse cx="113" cy="61" rx="8" ry="13" transform="rotate(-16 113 61)" />
					<path d="M72 70c2-9 10-13 18-14M82 182h20 M95 96v68" />
				</g>
			{/each}
			<circle cx="160" cy="133" r="4" />
		{:else if outline === 'camera'}
			<path d="M64 1v228 M66 60h54 M269 41h89 M268 189h90" />
			<rect x="82" y="21" width="42" height="22" rx="4" />
			<rect x="275" y="13" width="42" height="15" rx="5" />
			{#each [83, 76, 58, 32] as radius (radius)}
				<circle cx="207" cy="124" r={radius} />
			{/each}
			<path d="M154 117a54 54 0 0 1 49-46m-19 50a24 24 0 0 1 17-20" stroke-width="3" />
			<circle cx="318" cy="76" r="7" />
		{:else}
			<rect x="11" y="11" width={w - 22} height={h - 22} rx={r - 9} class="fine" />
			<path d="M38 182v10m-5-7a8 8 0 1 0 10 0" />
		{/if}
	</g>
	<rect width={w} height={h} rx={r} stroke-width="2.6" />
</svg>

{#if outline === 'desktop' || outline === 'universal'}
	<div class="direction" class:tower={outline === 'desktop'} aria-hidden="true">
		<span>↑ Сзади</span>
		<span>↓ Спереди</span>
	</div>
{/if}

<style>
	.direction {
		position: absolute;
		inset: 24% 0;
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		align-items: center;
		color: var(--text-2);
		font-size: var(--text-md);
		line-height: var(--leading-tight);
		font-weight: 600;
		opacity: var(--detail-opacity, 1);
		pointer-events: none;
	}
	.tower {
		inset: 8% 0 12%;
	}
	svg {
		display: block;
		width: 100%;
		height: 100%;
		overflow: visible;
		color: var(--text-3);
		pointer-events: none;
	}
	.fine {
		opacity: 0.78;
		stroke-width: 1.2;
	}
	.details {
		opacity: var(--detail-opacity, 1);
	}
</style>
