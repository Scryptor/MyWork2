<!-- «Печать ▾» of an order (spec 7, plan 6): the acts and the sticker, the warranty acts of an order that
     was issued, and «Предпросмотр…» of the act Ctrl/⌘P prints, where the others can be chosen too. On a
     phone the button is an icon. -->
<script lang="ts">
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Eye from '@lucide/svelte/icons/eye';
	import FileText from '@lucide/svelte/icons/file-text';
	import Tag from '@lucide/svelte/icons/tag';
	import Printer from '@lucide/svelte/icons/printer';
	import type { DocumentKind } from '$api/DocumentKind';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import { canPrintDirectly } from './platform.js';
	import { intakeCopyItems, type IntakeCopies } from './intake-copies.js';
	import {
		checklistTitle,
		documentName,
		menuDocuments,
		printTarget,
		shortcutKind
	} from './print.svelte.js';

	let {
		intakeCheck = false,
		outgoingCheck = false,
		oncheck,
		issued,
		wasIssued,
		boughtOut = false,
		compact = false,
		variant = 'secondary',
		onprint,
		onpreview
	}: {
		/** The order is issued: Ctrl/⌘P prints its issue act, not the intake act. */
		intakeCheck?: boolean;
		outgoingCheck?: boolean;
		oncheck?: (stage: 'intake' | 'outgoing') => void;
		issued: boolean;
		/** It has a date of issue: the warranty acts are there too. */
		wasIssued: boolean;
		boughtOut?: boolean;
		/** Only the icon (a phone). */
		compact?: boolean;
		variant?: 'ghost' | 'secondary';
		onprint: (kind: DocumentKind, copies?: IntakeCopies) => void;
		/** «Предпросмотр…»: the act of Ctrl/⌘P, and the documents of the menu to switch to. */
		onpreview: (kind: DocumentKind, kinds: readonly DocumentKind[]) => void;
	} = $props();

	const t = ru.print;

	const items = $derived.by<MenuItem[]>(() => {
		const kinds = menuDocuments(wasIssued, boughtOut);
		const main = shortcutKind(issued && !boughtOut);
		const item = (kind: DocumentKind): MenuItem => ({
			icon: kind === 'sticker' ? Tag : FileText,
			label: canPrintDirectly()
				? t.menuCopies(documentName(kind), printTarget(kind).copies)
				: documentName(kind),
			shortcut: kind === main ? workspaceKeys.value.printAct : undefined,
			onselect: () => onprint(kind)
		});
		const warranty = kinds.filter((k) => k.startsWith('warranty_'));
		return [
			{ heading: documentName('intake_act') },
			...intakeCopyItems((copies) => onprint('intake_act', copies)),
			{ separator: true },
			...kinds.filter((k) => k !== 'intake_act' && !warranty.includes(k)).map(item),
			{ separator: true },
			...warranty.map(item),
			...(intakeCheck
				? [{ icon: FileText, label: checklistTitle('intake'), onselect: () => oncheck?.('intake') }]
				: []),
			...(outgoingCheck
				? [
						{
							icon: FileText,
							label: checklistTitle('outgoing'),
							onselect: () => oncheck?.('outgoing')
						}
					]
				: []),
			{ label: t.previewItem, icon: Eye, onselect: () => onpreview(main, kinds) }
		];
	});
</script>

<DropdownMenu {items} label={t.print}>
	{#snippet trigger(props)}
		{#if compact}
			<IconButton {...props} label={t.print} icon={Printer} {variant} />
		{:else}
			<Button {...props} {variant} icon={Printer} iconEnd={ChevronDown}>{t.print}</Button>
		{/if}
	{/snippet}
</DropdownMenu>
