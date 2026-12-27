<!-- What happened to the changes of a settings screen: saving, saved, or not saved with «Повторить». -->
<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import type { SettingsEditor } from './settings-editor.svelte.js';

	let { editor, failure }: { editor: SettingsEditor; failure?: string } = $props();

	const t = ru.save;
</script>

<div class="note" role="status">
	{#if failure || editor.error}
		<span class="failed">{failure ?? `${t.failed}: ${editor.error?.message}`}</span>
		{#if editor.error && !editor.canEdit}
			<Button
				size="sm"
				variant="ghost"
				busy={editor.checkingAccess}
				onclick={() => void editor.checkAccess()}>{t.checkAccess}</Button
			>
			{#if editor.accessError}
				<span class="failed">{t.accessFailed(editor.accessError)}</span>
			{/if}
		{:else if editor.error && editor.canRetry}
			<Button size="sm" variant="ghost" onclick={() => editor.retry()}>{ru.common.retry}</Button>
		{/if}
	{:else if editor.fieldsFailed}
		<span class="failed">{t.checkFields}</span>
	{:else if editor.state === 'saving'}
		<span>{t.saving}</span>
	{:else if editor.state === 'saved'}
		<span>{t.saved}</span>
	{/if}
</div>

<style>
	.note {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--control-sm);
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.failed {
		color: var(--danger-text);
		overflow-wrap: anywhere;
	}
</style>
