<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { layers } from '#lib/design/layers.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { releasePage } from '#lib/platform/updates.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import ReleaseNotes from './ReleaseNotes.svelte';
	import { updates } from './updates.svelte.js';

	const t = ru.updates;
	const about = resolve('settings/about');
	const installed = $derived(updates.installed);
	const interrupted = $derived(updates.interrupted);

	onMount(() => updates.watch(() => layers.blocking));

	$effect(() => {
		const version = updates.notice;
		if (!version || installed || interrupted) return;
		if (page.url.pathname === about) {
			updates.dismissNotice();
			return;
		}
		const id = toast.show({
			message: t.available(version),
			action: { label: t.details, run: () => goto(about) },
			dismissLabel: t.later,
			duration: 20000,
			onclose: updates.dismissNotice
		});
		return () => toast.dismiss(id);
	});
</script>

{#if installed}
	<Dialog bind:open={() => true, updates.dismissInstalled} title={t.installed(installed.version)}>
		<ReleaseNotes notes={installed.notes} compact />
		{#snippet footer()}
			<Button variant="ghost" href={releasePage(installed.url)}>{t.page}</Button>
			<Button variant="primary" onclick={updates.dismissInstalled}>{t.understood}</Button>
		{/snippet}
	</Dialog>
{:else if interrupted}
	<Dialog bind:open={() => true, updates.dismissInterrupted} title={t.interrupted}>
		<p>{interrupted}</p>
		<p>{t.retry}</p>
		{#snippet footer()}
			<Button onclick={updates.dismissInterrupted}>{t.later}</Button>
			<Button
				variant="primary"
				onclick={() => {
					updates.dismissInterrupted();
					void goto(about);
				}}>{t.open}</Button
			>
		{/snippet}
	</Dialog>
{/if}
