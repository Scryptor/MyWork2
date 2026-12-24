<script lang="ts">
	import type { Snippet } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import TicketQr from '#lib/mobile/TicketQr.svelte';

	let { link, children }: { link: string; children?: Snippet } = $props();
</script>

<div class="page">
	<div class="qr"><TicketQr {link} label={ru.pcDiagnostics.qrPage} /></div>
	<div class="body">
		<strong>{link}</strong>
		{@render children?.()}
	</div>
</div>

<style>
	.page {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
	}
	.qr {
		width: 7rem;
		max-width: 100%;
	}
	.body {
		display: grid;
		gap: var(--space-2);
		flex: 1 1 16rem;
		min-width: 0;
		grid-template-columns: minmax(0, 1fr);
	}
	strong {
		font-family: var(--font-mono);
		user-select: all;
		overflow-wrap: anywhere;
	}
</style>
