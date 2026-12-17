<!-- Доступно и без связи с хостом. Загрузка этой страницы не требует входа и запросов API. -->
<script lang="ts">
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import { resolve } from '$app/paths';
	import KeyRound from '@lucide/svelte/icons/key-round';
	import { ru } from '#lib/i18n/ru.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import type { NetworkStatus } from '#lib/platform/network.js';
	import Network from '#lib/settings/Network.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Unlock from './Unlock.svelte';

	const desktop = isTauri();
	let network = $state.raw<NetworkStatus>();
	let expanded = $state(false);
</script>

<svelte:head><title>{ru.network.connection}</title></svelte:head>

<main tabindex="-1">
	<div class="panel">
		<h1>{ru.network.connection}</h1>
		{#if desktop && network?.mode === 'client' && network.vps_owner === true}
			<Card padding="sm">
				<Disclosure title="Восстановить связь с VPS" icon={KeyRound} bind:expanded inset>
					{#if expanded}<Unlock viaHttps={network.vps_private !== true} />{/if}
				</Disclosure>
			</Card>
		{/if}
		<Network onstatus={(value) => (network = value)} />
		<SupportJournal />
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
