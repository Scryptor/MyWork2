<!-- The list of the firm's links printed as QR codes (plan 8.3): the built-in ones can be switched off and
     renamed, an own one can also be deleted — its toast «Вернуть» puts it back in its place with its id
     (templates print its QR by the id). The list goes to the server whole, as it is edited. -->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import ImagePlus from '@lucide/svelte/icons/image-plus';
	import Plus from '@lucide/svelte/icons/plus';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import type { FirmLink } from '$api/FirmLink';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Raster from '#lib/labels/Raster.svelte';
	import { iconChoice } from '#lib/qr/icons.js';
	import QrIconField from '#lib/qr/QrIconField.svelte';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { isBuiltin, MAX_LINKS, newLinkId, newLinkName } from './firm-links.js';
	import type { SettingsEditor } from './settings-editor.svelte.js';

	let { editor, reading = $bindable() }: { editor: SettingsEditor; reading?: Promise<void> } =
		$props();
	let opened = $state<string | null>(null);

	function trackReading(request: Promise<void>) {
		reading = request;
		void request.finally(() => {
			if (reading === request) reading = undefined;
		});
	}

	const t = ru.settings;
	const locked = $derived(!editor.canEdit);
	const links = $derived(editor.value('firm_links', app.settings.firm_links) ?? []);

	/** Changes one link: a text goes after a pause, a switch at once. */
	function change(i: number, patch: Partial<FirmLink>, now: boolean) {
		const next = links.map((l, k) => (k === i ? { ...l, ...patch } : l));
		if (now) editor.commit('firm_links', next);
		else editor.edit('firm_links', next);
	}
	function chooseIcon(id: string, icon: string) {
		if (locked || !app.firmLinkIconsSupported) return;
		const i = links.findIndex((l) => l.id === id);
		if (i < 0) return;
		const next = [...links];
		const link = { ...next[i]! };
		if (icon) link.qr_icon = icon;
		else delete link.qr_icon;
		next[i] = link;
		editor.commit('firm_links', next);
	}

	function add() {
		const next = [
			...links,
			{
				id: newLinkId(links),
				name: newLinkName(links, t.linkNewName),
				url: '',
				enabled: true
			}
		];
		editor.commit('firm_links', next);
	}

	/**
	 * The toasts «Ссылка … удалена» on screen. They go with the list:
	 * «Вернуть» never writes from a closed page.
	 */
	let undoToasts: string[] = [];

	function remove(i: number) {
		const link = links[i];
		if (!link) return;
		if (opened === link.id) opened = null;
		editor.commit(
			'firm_links',
			links.filter((_, k) => k !== i)
		);
		const id = toast.show({
			message: t.linkRemoved(link.name),
			action: { label: t.linkRestore, run: () => restore(link, i) },
			onclose: () => (undoToasts = undoToasts.filter((u) => u !== id))
		});
		undoToasts = [...undoToasts, id];
	}
	/** Back to its place (or to the end of a shorter list), unless a link with its id is there again. */
	function restore(link: FirmLink, at: number) {
		if (links.some((l) => l.id === link.id)) return;
		const next = [...links];
		next.splice(Math.min(at, next.length), 0, link);
		editor.commit('firm_links', next);
	}

	onDestroy(() => {
		for (const id of undoToasts) toast.dismiss(id);
	});
</script>

<TextInput
	label={t.statusUrl}
	hint={t.statusUrlHint}
	placeholder="https://service.example"
	inputmode="url"
	maxlength={500}
	readonly={locked}
	error={editor.fieldError('status_url')}
	bind:value={
		() => editor.value('status_url', app.settings.status_url) ?? '',
		(v) => editor.type('status_url', v)
	}
	onblur={() => void editor.flush({ retryFailed: false })}
	onenter={() => editor.commitTyped('status_url')}
/>

<ul class="links" aria-label={t.qrLinks}>
	{#each links as link, i (link.id)}
		{@const expanded = opened === link.id && !locked}
		{@const icon = iconChoice(link.qr_icon)}
		{@const iconError = editor.fieldError(`firm_links.${i}.qr_icon`)}
		<li role="group" aria-label={link.name}>
			<div class="head">
				<Switch
					label={t.linkEnabled}
					disabled={locked}
					bind:checked={() => link.enabled, (v) => change(i, { enabled: v }, true)}
				/>
				<div class="actions">
					{#if app.firmLinkIconsSupported}
						<Button
							size="sm"
							disabled={locked || !!reading}
							iconEnd={locked ? undefined : expanded ? ChevronUp : ChevronDown}
							aria-expanded={locked ? undefined : expanded}
							aria-label={`Значок QR-кода, ${icon.title}`}
							onclick={() => (opened = expanded ? null : link.id)}
						>
							<span class="icon-label">
								{#if icon.png}
									<span class="mini"><Raster png={icon.png} alt="" /></span>
								{:else}
									<ImagePlus size={16} aria-hidden="true" />
								{/if}
								Значок QR-кода
							</span>
						</Button>
					{/if}
					{#if !isBuiltin(link.id) && !locked}
						<IconButton size="sm" label={t.linkRemove} icon={Trash2} onclick={() => remove(i)} />
					{/if}
				</div>
			</div>
			<div class="pair">
				<TextInput
					label={t.linkName}
					readonly={locked}
					error={editor.fieldError(`firm_links.${i}.name`)}
					bind:value={() => link.name, (v) => change(i, { name: v }, false)}
					onblur={() => void editor.flush({ retryFailed: false })}
				/>
				<TextInput
					label={t.linkUrl}
					placeholder={t.linkUrlPlaceholder}
					inputmode="url"
					readonly={locked}
					error={editor.fieldError(`firm_links.${i}.url`)}
					bind:value={() => link.url, (v) => change(i, { url: v }, false)}
					onblur={() => void editor.flush({ retryFailed: false })}
				/>
			</div>
			{#if expanded && app.firmLinkIconsSupported}
				<QrIconField
					showLegend={false}
					value={link.qr_icon}
					target={link.id}
					onchange={(value) => chooseIcon(link.id, value)}
					onupload={trackReading}
				/>
			{/if}
			{#if iconError}<p class="error" role="alert">{iconError}</p>{/if}
		</li>
	{/each}
</ul>
{#if editor.fieldError('firm_links')}
	<p class="error" role="alert">{editor.fieldError('firm_links')}</p>
{/if}
{#if !locked}
	<div>
		<Button size="sm" icon={Plus} disabled={links.length >= MAX_LINKS} onclick={add}
			>{t.linkAdd}</Button
		>
	</div>
{/if}

<style>
	.links {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.links li {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	.links li:first-child {
		padding-top: 0;
		border-top: 0;
	}
	.head,
	.actions,
	.icon-label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.head {
		flex-wrap: wrap;
		justify-content: space-between;
	}
	.mini {
		width: var(--space-4);
		height: var(--space-4);
		border-radius: var(--radius-xs);
		background: var(--qr-background);
	}
	.pair {
		display: grid;
		grid-template-columns: 1fr 2fr;
		gap: var(--space-3);
	}
	:global([data-width='xs']) .pair {
		grid-template-columns: minmax(0, 1fr);
	}
	.error {
		margin: 0;
		color: var(--danger);
		font-size: var(--text-sm);
	}
</style>
