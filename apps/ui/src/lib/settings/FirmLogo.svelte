<!-- The firm's logo of «Документы и реквизиты»: the picture, and with the right to change the settings «Загрузить…»
     and «Удалить» (after a confirmation). The server takes PNG, JPEG and WebP and says in Russian why not. -->
<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import type { FirmLogo } from '$api/FirmLogo';
	import { getLogoInfo, logoUrl, releaseLogoUrl, removeLogo, uploadLogo } from '#lib/api/logo.js';
	import { errorReason } from '#lib/api/client.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';

	let {
		canEdit,
		saving = $bindable(),
		failure = $bindable()
	}: {
		canEdit: boolean;
		saving?: Promise<void>;
		failure?: string;
	} = $props();

	const t = ru.settings;
	/** What is known of the logo; undefined while it is read. */
	let info = $state<FirmLogo | null | undefined>(undefined);
	let url = $state<string | null>(null);
	let loading = $state(false);
	let loadError = $state<string>();
	const busy = $derived(loading || !!saving);
	let confirming = $state(false);
	let input = $state<HTMLInputElement | null>(null);
	/** False once the screen is gone: an address that comes after it is let go at once. */
	let alive = true;

	async function load() {
		loadError = undefined;
		loading = true;
		try {
			const next = await getLogoInfo();
			const address = next === null ? null : await logoUrl();
			if (!alive) {
				if (address !== null) releaseLogoUrl(address);
				return;
			}
			info = next;
			url = address;
			// The logo went between the two requests.
			if (next !== null && address === null) info = null;
		} catch (e) {
			if (alive) loadError = errorReason(e);
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		void load();
	});
	onDestroy(() => {
		alive = false;
		// Its own address only: one made since for another screen stays.
		if (url !== null) releaseLogoUrl(url);
	});

	// Общая форма ждёт только изменений. Ошибка чтения картинки после записи
	// не означает, что сервер отказался сохранить логотип.
	function change(write: () => Promise<void>) {
		if (!canEdit || busy) return;
		loadError = undefined;
		failure = undefined;
		saving = write()
			.catch((e) => {
				if (alive) failure = errorReason(e);
			})
			.finally(() => {
				saving = undefined;
			});
		return saving;
	}

	function choose(event: Event) {
		const target = event.currentTarget as HTMLInputElement;
		const file = target.files?.[0];
		target.value = '';
		if (!file) return;
		return change(async () => {
			await uploadLogo(file);
			if (alive) await load();
		});
	}

	function remove() {
		return change(async () => {
			await removeLogo();
			if (!alive) return;
			if (url !== null) releaseLogoUrl(url);
			url = null;
			info = null;
		});
	}
</script>

<div class="logo">
	<p class="note">{t.logoNote}</p>
	{#if info === undefined}
		{#if !loadError}<Spinner />{/if}
	{:else if info !== null && url !== null}
		<div class="picture"><img src={url} alt={t.logoAlt} /></div>
		<p class="note">{t.logoSize(info.width, info.height)}</p>
	{:else}
		<p class="none">{t.logoNone}</p>
	{/if}
	{#if loadError || failure}
		<Callout tone="danger">
			{loadError ?? failure}
			{#snippet actions()}
				{#if loadError}<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>{/if}
			{/snippet}
		</Callout>
	{/if}
	{#if canEdit && info !== undefined}
		<div class="buttons">
			<input
				bind:this={input}
				type="file"
				hidden
				aria-label={t.logoFile}
				accept="image/png,image/jpeg,image/webp"
				onchange={choose}
			/>
			<Button size="sm" {busy} onclick={() => input?.click()}
				>{info ? t.logoReplace : t.logoUpload}</Button
			>
			{#if info}
				<Button size="sm" variant="danger" disabled={busy} onclick={() => (confirming = true)}
					>{t.logoRemove}</Button
				>
			{/if}
		</div>
	{/if}
</div>

<ConfirmDialog
	bind:open={confirming}
	title={t.logoRemoveTitle}
	description={t.logoRemoveText}
	confirmLabel={t.logoRemove}
	onconfirm={remove}
/>

<style>
	.logo {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.note,
	.none {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.picture {
		align-self: flex-start;
		padding: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.picture img {
		display: block;
		max-width: 100%;
		max-height: 8rem;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
