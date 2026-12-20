<!-- «О программе»: сведения об установке, ссылки и реквизиты проекта.
     Для сведений о базе и папке данных нужно право settings_manage. -->
<script lang="ts">
	import Copy from '@lucide/svelte/icons/copy';
	import { onMount } from 'svelte';
	import type { AboutInfo } from '$api/AboutInfo';
	import { getAbout } from '#lib/api/catalogs.js';
	import { errorMessage } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import UpdateSettings from '#lib/settings/UpdateSettings.svelte';
	import { creatorTelegram, creatorVk } from '#lib/support/contacts.js';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.settings;
	const versionLabel = isTauri() ? ru.updates.serverVersion : t.version;
	let about = $state<AboutInfo | null>(null);
	let failure = $state<string | null>(null);
	const readonly = !app.can('settings_manage');

	onMount(() => void load());

	async function load() {
		if (readonly) return;
		failure = null;
		try {
			about = await getAbout();
		} catch (e) {
			failure = errorMessage(e);
		}
	}

	async function copyDir(dir: string) {
		try {
			await navigator.clipboard.writeText(dir);
			toast.show({ message: t.copied });
		} catch {
			toast.show({ message: ru.api.failed });
		}
	}
</script>

<h1 class="title">{t.about}</h1>

<UpdateSettings manage={!readonly} />

{#if readonly}
	<Callout tone="info">{t.readOnly}</Callout>
	<Card>
		<dl class="kv">
			<dt>{versionLabel}</dt>
			<dd>{app.server.version}</dd>
		</dl>
	</Card>
{:else if failure}
	<Callout tone="danger" title={t.loadFailed}
		>{failure}
		{#snippet actions()}
			<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>
		{/snippet}
	</Callout>
{:else if about}
	<Card>
		<dl class="kv">
			<dt>{versionLabel}</dt>
			<dd>{about.version}</dd>
			<dt>{t.database}</dt>
			<dd>{about.database}</dd>
			<dt class="with-help">
				{t.dataDir}
				<HelpHint title={t.dataDir} text={ru.help.dataDir} />
			</dt>
			<dd class="dir">
				{#if about.data_dir}
					<span class="path">{about.data_dir}</span>
					<Button size="sm" icon={Copy} onclick={() => copyDir(about!.data_dir!)}>{t.copy}</Button>
				{:else}
					<span class="muted">{t.dataDirUnknown}</span>
				{/if}
			</dd>
			<dt>{t.orderCount}</dt>
			<dd>{about.orders}</dd>
			<dt>{t.clientCount}</dt>
			<dd>{about.clients}</dd>
		</dl>
	</Card>
{/if}

<Card>
	<h2 class="subtitle">{ru.support.about}</h2>
	<p class="hint">{ru.support.aboutHint}</p>
	<SupportJournal version={about?.version ?? app.server.version} />
</Card>

<Card>
	<h2 class="subtitle">{t.projectContacts}</h2>
	<ul class="project-links">
		<li><a href="https://github.com/Scryptor/MyWork2">{t.projectRepository}</a></li>
		<li><a href="https://github.com/Scryptor/MyWork2/releases">{t.projectDownload}</a></li>
		<li><a href="https://vk.ru/clubremontuchet">{t.communityVk}</a></li>
		<li><a href="https://t.me/mywork2">{t.communityTelegram}</a></li>
		<li><a href={creatorVk} rel="external noreferrer">{t.creatorVk}</a></li>
		<li><a href={creatorTelegram} rel="external noreferrer">{t.creatorTelegram}</a></li>
	</ul>
</Card>

<Card>
	<h2 class="subtitle">{t.projectSupport}</h2>
	<dl class="kv donation-details">
		<dt>{t.donationCard}</dt>
		<dd class="num">2200 7001 5061 4955</dd>
		<dt>{t.donationRecipient}</dt>
		<dd>Игорь А.</dd>
	</dl>
</Card>

<style>
	.title {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
	.subtitle {
		margin: 0 0 var(--space-2);
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.hint {
		margin: 0 0 var(--space-3);
		color: var(--text-2);
	}
	.project-links {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-2) var(--space-4);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.project-links a {
		color: var(--accent-text);
	}
	.kv {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--space-2) var(--space-4);
		align-items: center;
		margin: 0;
		font-size: var(--text-md);
	}
	dt {
		color: var(--text-3);
	}
	.with-help {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	dd {
		margin: 0;
		min-width: 0;
	}
	.dir {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.path {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.muted {
		color: var(--text-3);
	}
	:global([data-width='xs']) .project-links,
	:global([data-width='xs']) .donation-details {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
