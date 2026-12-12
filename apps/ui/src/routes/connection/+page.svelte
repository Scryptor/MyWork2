<!-- Доступно и без связи с хостом. Загрузка этой страницы не требует входа и запросов API. -->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { ru } from '#lib/i18n/ru.js';
	import Network from '#lib/settings/Network.svelte';
	import Button from '#lib/ui/Button.svelte';
</script>

<svelte:head><title>{ru.network.connection}</title></svelte:head>

<main tabindex="-1">
	<div class="panel">
		<h1>{ru.network.connection}</h1>
		<Network />
		<Button href={resolve('orders')}>{ru.network.back}</Button>
	</div>
</main>

<style>
	main {
		box-sizing: border-box;
		height: 100dvh;
		overflow-y: auto;
		display: flex;
		padding: var(--space-4);
		background: var(--bg);
		color: var(--text);
	}
	.panel {
		margin: auto;
		width: min(32rem, 100%);
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
</style>
