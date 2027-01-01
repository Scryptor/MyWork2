<!-- The properties of a QR code: where the link comes from (a link of the firm's list or one's own, with
     fields of the order), the side of the square in millimetres, the caption under it and the alignment. A
     link of the firm that is empty, switched off or gone from the list prints nothing: the hint says so
     and leads to where the links are set. -->
<script lang="ts">
	import { getContext, untrack } from 'svelte';
	import { resolve } from '$app/paths';
	import { forOrder } from '#lib/print/print.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from '#lib/ui/Callout.svelte';
	import AlignField from './AlignField.svelte';
	import Select from '#lib/ui/Select.svelte';
	import QrIconField from '#lib/qr/QrIconField.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { QR_LINK_MAX } from '../defaults.js';
	import type { TemplateEditor } from '../editor.svelte.js';
	import { SHEET_CONTEXT, type SheetDraft } from '../sheet-draft.svelte.js';
	import InsertField from '../InsertField.svelte';
	import { replaceBlock, type BlockPath } from '../ops.js';
	import { blockProps } from './block-props.svelte.js';
	import { chooseLink, linkName, qrSource, STATUS_SOURCE } from '../qr.js';
	import NumberField from './NumberField.svelte';

	let { editor, path }: { editor: TemplateEditor; path: BlockPath } = $props();

	const t = ru.templates;
	const sheet = getContext<(() => SheetDraft | null) | undefined>(SHEET_CONTEXT);
	// При отмене и размонтировании QrIconField снимает блокировку с исходного редактора.
	const onbusy = $derived.by(() => {
		const pending = editor.pendingIcons;
		const draft = sheet?.();
		const field = Symbol();
		return (busy: boolean) => {
			if (busy) pending.add(field);
			else pending.delete(field);
			draft?.invalidField(field, busy);
		};
	});
	const p = blockProps(
		() => editor,
		() => path,
		'qr'
	);
	const body = $derived(p.body);
	const { set } = p;
	const links = $derived(app.settings.firm_links);
	/** The id of the link of the list the block takes, null for a link of its own. */
	const linkId = $derived(body ? qrSource(body.link) : null);
	const statusLink = $derived(linkId === STATUS_SOURCE);
	const withOrder = $derived(forOrder(editor.template.kind));
	const firmLink = $derived(links.find((l) => l.id === linkId));
	const inherited = $derived(
		app.firmLinkIconsSupported && linkId !== null && !statusLink
			? (firmLink?.qr_icon ?? '')
			: undefined
	);
	/** A link the list lacks: the hint around the link to the settings, where it can be added again. */
	const gone = $derived(
		linkId !== null && !statusLink && !firmLink ? t.qrLinkGone(linkName(linkId)) : null
	);
	/** What else keeps the code from printing, as the hint says it. */
	const problem = $derived.by(() => {
		if (statusLink) return app.settings.status_url ? null : t.qrStatusMissing;
		if (linkId === null || !firmLink) return null;
		if (!firmLink.enabled) return t.qrLinkOff;
		return firmLink.url.trim() ? null : t.qrMissing;
	});
	let linkField = $state<HTMLInputElement | null>(null);
	/**
	 * The link written here as «своя» (by «Своя ссылка» or in the field; the one the block opened with,
	 * when it is not a firm's): while the block's link is still it, the link stays «своя» even when it
	 * reads as a firm's one, so the field does not vanish under the caret. A link picked in the list
	 * ends it; so does an undo to another link, which shows as what it is.
	 */
	let own = $state<string | null>(untrack(() => (body && linkId === null ? body.link : null)));
	const custom = $derived(linkId === null || (body !== null && own === body.link));

	/** The link typed (or a field put) into the field. */
	function write(link: string) {
		own = link;
		set({ link }, 'link');
	}

	function setIcon(icon: string) {
		const block = p.block;
		if (!block || !body) return;
		const next = { ...body };
		if (icon) next.qr_icon = icon;
		else delete next.qr_icon;
		editor.edit(replaceBlock(editor.template, path, { ...block, body: next }));
	}

	function choose(value: string | null) {
		const block = p.block;
		if (!block || !body || value === null) return;
		// «Своя ссылка» again leaves the link as it is typed.
		if (value === 'custom' && custom) return;
		const next = chooseLink(body, value, links);
		own = value === 'custom' ? next.link : null;
		editor.edit(replaceBlock(editor.template, path, { ...block, body: next }));
	}

	/** The links of the list in their order, the one of an old block that the list lacks (by its name), «своя ссылка». */
	const sources = $derived([
		...links.map((l) => ({ value: l.id, label: l.enabled ? l.name : t.qrLinkOffItem(l.name) })),
		...(linkId !== null && !statusLink && !firmLink
			? [{ value: linkId, label: linkName(linkId) }]
			: []),
		...(withOrder || statusLink ? [{ value: STATUS_SOURCE, label: t.qrStatus }] : []),
		{ value: 'custom', label: t.qrCustom }
	]);
</script>

{#if body}
	<div class="props">
		<Select
			label={t.qrSource}
			items={sources}
			bind:value={() => (custom || linkId === null ? 'custom' : linkId), choose}
		/>
		{#if custom}
			<div class="one">
				<TextInput
					label={t.qrLink}
					hint={t.qrLinkHint}
					maxlength={QR_LINK_MAX}
					bind:ref={linkField}
					bind:value={() => body.link, write}
				/>
				<InsertField
					kind={editor.template.kind}
					name={t.qrLink}
					target={linkField}
					value={body.link}
					onchange={write}
				/>
			</div>
		{/if}
		<NumberField
			label={t.qrSize}
			value={body.size_mm}
			min={10}
			max={100}
			onchange={(n) => n !== null && set({ size_mm: n }, 'size_mm')}
		/>
		<TextInput
			label={t.qrCaption}
			maxlength={200}
			bind:value={() => body.caption, (v) => set({ caption: v }, 'caption')}
		/>
		<AlignField value={body.align} onchange={(align) => set({ align })} />
		<QrIconField
			value={body.qr_icon}
			target={editor.template}
			{onbusy}
			{inherited}
			onchange={setIcon}
		/>
		{#if gone}
			<Callout tone="info">
				{gone[0]}<a href={resolve('settings/documents')}>{t.documentsSettingsLink}</a>{gone[1]}
			</Callout>
		{:else if problem}
			<Callout tone="info">
				{problem}
				<a href={resolve('settings/documents')}>{t.documentsSettingsLink}</a>
			</Callout>
		{/if}
	</div>
{/if}

<style>
	.props {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.one {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
</style>
