<!-- Старые общие вложения оставляем у прежнего владельца. Заказ для них неизвестен. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import Paperclip from '@lucide/svelte/icons/paperclip';
	import type { Attachment } from '$api/Attachment';
	import { downloadAttachment, listClientAttachments } from '#lib/api/attachments.js';
	import { errorMessage } from '#lib/api/client.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import FileList from '#lib/ui/FileList.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	let { clientId }: { clientId: number } = $props();
	let files = $state.raw<Attachment[]>([]);
	let error = $state('');

	async function load() {
		error = '';
		try {
			files = await listClientAttachments(clientId);
		} catch (e) {
			error = errorMessage(e);
		}
	}
	onMount(() => void load());
</script>

{#if files.length || error}
	<Card padding="sm">
		<Section title={ru.client.files} icon={Paperclip} region>
			{#if error}
				<Callout tone="danger" title={ru.media.loadFailed}>
					{error}
					{#snippet actions()}
						<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>
					{/snippet}
				</Callout>
			{:else}
				<FileList
					{files}
					readonly
					ondownload={(file) =>
						void downloadAttachment(file).catch((e) =>
							toast.show({ message: errorMessage(e), tone: 'danger' })
						)}
				/>
			{/if}
		</Section>
	</Card>
{/if}
