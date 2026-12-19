<script lang="ts">
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from '#lib/ui/Callout.svelte';
	import './catalog.css';
	let { changes, problem }: { changes: string[] | null; problem: string } = $props();
</script>

{#if changes || problem}
	<Callout tone={problem ? 'danger' : 'warning'}>
		<div class="stock-offer-issue">
			<TriangleAlert size={16} aria-hidden="true" />
			<div>
				{problem || ru.stock.catalog.conflict}
				{#each changes ?? [] as line (line)}<div>{line}</div>{/each}
			</div>
		</div>
	</Callout>
{/if}
