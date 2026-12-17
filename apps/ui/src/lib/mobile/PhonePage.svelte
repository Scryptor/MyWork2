<script lang="ts">
	import type { Component } from 'svelte';
	import { resetSupport } from '#lib/support/journal.js';
	import { page } from '$app/state';
	import '#lib/app/page-card.css';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from '#lib/ui/Callout.svelte';
	import { discardCode, takeCode } from './fragment.js';

	let {
		load
	}: {
		load: () => Promise<{ default: Component<{ initialCode: string | null }> }>;
	} = $props();

	// Модуль сеанса при импорте читает хранилище. На проверочной странице
	// не загружаем его и даже при наличии фрагмента не обмениваем билет.
	const check = $derived(page.url.searchParams.get('check') === '1');
	let invitation = $state.raw<{ code: string | null }>();
	function readInvitation() {
		resetSupport();
		if (check) {
			discardCode();
			invitation = undefined;
			return;
		}
		// В той же вкладке меняется только фрагмент. Даже повторное сканирование
		// того же QR должно закрыть прежнюю камеру и очистить введённые цифры.
		invitation = { code: takeCode() };
	}
	$effect(readInvitation);
</script>

<svelte:window onhashchange={readInvitation} />
<svelte:head>
	<meta name="referrer" content="same-origin" />
	{#if check}<title>{ru.mobile.checkOpened} · MyWork</title>{/if}
	<meta name="robots" content="noindex, nofollow" />
</svelte:head>

{#if check}
	<main class="mw-page-center">
		<section class="mw-page-card">
			<h1>{ru.mobile.checkOpened}</h1>
			<Callout tone="success">{ru.mobile.checkPhone}</Callout>
		</section>
	</main>
{:else if invitation}
	{#await load()}
		<main class="mw-page-center"><p role="status">{ru.common.loading}</p></main>
	{:then { default: Form }}
		{#key invitation}
			<Form initialCode={invitation.code} />
		{/key}
	{:catch}
		<main class="mw-page-center"><Callout tone="danger">{ru.mobile.offline}</Callout></main>
	{/await}
{/if}
