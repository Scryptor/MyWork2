<script lang="ts">
	let {
		label,
		categories,
		reportTimeline
	}: { label: string; categories: string[]; reportTimeline?: object } = $props();
</script>

{#if reportTimeline}<h2>{label}</h2>{/if}
<div role="img" aria-label={label} data-categories={categories.join('|')}></div>
