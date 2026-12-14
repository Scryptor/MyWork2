<script lang="ts">
	import { qrRows } from './address.js';

	let { link, label }: { link: string; label: string } = $props();
	const rows = $derived(qrRows(link));
	const path = $derived(
		rows
			.map((row, y) =>
				Array.from(
					row.matchAll(/1+/g),
					(m) => 'M' + m.index + ' ' + y + 'h' + m[0].length + 'v1h-' + m[0].length + 'z'
				).join('')
			)
			.join('')
	);
</script>

<svg
	role="img"
	aria-label={label}
	viewBox={'0 0 ' + rows.length + ' ' + rows.length}
	shape-rendering="crispEdges"
>
	<path d={path} />
</svg>

<style>
	svg {
		display: block;
		width: min(100%, var(--qr-width));
		aspect-ratio: 1;
		justify-self: center;
		fill: var(--qr-ink);
		background: var(--qr-background);
		border-radius: var(--radius-md);
	}
</style>
