<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page, updated } from '$app/state';
	import { onReconnect } from '#lib/api/order-events.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import { app } from '#lib/app/context.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { releasePage } from '#lib/platform/updates.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import ReleaseNotes from './ReleaseNotes.svelte';
	import { reloadForUpdate } from './page-version.js';
	import { updates } from './updates.svelte.js';
	import { outdatedSide } from './version-warning.js';

	const t = ru.updates;
	const about = resolve('settings/about');
	const onAbout = $derived(page.url.pathname === about);
	const installed = $derived(updates.installed);
	const interrupted = $derived(updates.interrupted);
	const clientVersion = $derived(updates.status?.mode === 'client' ? updates.status.current : null);
	const serverVersion = $derived(app.server.version);
	let clientWarningOpen = $state(false);

	onMount(() => updates.watch(() => layers.blocking));
	onMount(() => {
		if (!isTauri()) return onReconnect(() => void updated.check().catch(() => {}));
	});

	$effect(() => {
		if (isTauri() || !updated.current) return;
		const id = toast.show({
			message: t.serverUpdated,
			action: {
				label: t.reload,
				run: async () => {
					if (!(await reloadForUpdate())) toast.show({ message: t.unsaved, tone: 'danger' });
				}
			},
			duration: 0
		});
		return () => toast.dismiss(id);
	});

	// При повторном чтении статуса в настройках сами номера не меняются.
	$effect(() => {
		if (!clientVersion || installed || interrupted) return;
		const side = outdatedSide(clientVersion, serverVersion);
		if (!side) return;
		clientWarningOpen = side === 'client';
		const id = toast.show({
			message: t.versionWarning(clientVersion, serverVersion, side),
			action: side === 'client' ? { label: t.openUpdates, run: () => goto(about) } : undefined,
			dismissLabel: t.understood,
			duration: 0,
			onclose: () => (clientWarningOpen = false)
		});
		return () => toast.dismiss(id);
	});

	$effect(() => {
		const version = updates.notice;
		if (!version || installed || interrupted) return;
		// В подсказке для устаревшего рабочего места уже есть переход к обновлениям.
		if (clientWarningOpen || onAbout) {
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
