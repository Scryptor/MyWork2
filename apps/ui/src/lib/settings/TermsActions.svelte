<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import type { TermsAutosave } from './terms-autosave.svelte.js';

	let { terms, label, locked }: { terms: TermsAutosave; label: string; locked: boolean } = $props();
	const t = ru.settings;
	const server = $derived(terms.conflict);
</script>

<Switch
	label={t.termsFormatted(label)}
	disabled={locked}
	bind:checked={() => terms.formatted, (v) => terms.setFormatted(v)}
/>

{#if server}
	<Callout tone="warning" title={t.termsChanged}>
		<Textarea
			label={t.termsOnServer(label)}
			value={server.text}
			hint={server.formatted ? t.termsNumbered : t.termsPlain}
			readonly
			minRows={3}
			maxRows={12}
		/>
		<div class="choices">
			<Button size="sm" onclick={() => terms.acceptServer()}>{t.acceptTerms}</Button>
			<Button size="sm" disabled={locked} onclick={() => terms.saveMine()}>{t.replaceTerms}</Button>
		</div>
	</Callout>
{/if}

<style>
	.choices {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
</style>
