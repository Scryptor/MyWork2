<script lang="ts">
	import { layers } from '#lib/design/layers.svelte.js';
	import type { Checklist } from '$api/Checklist';
	import type { Order } from '$api/Order';
	import type { Media } from '#lib/orders/photos.svelte.js';
	import type { OrderEditor } from '#lib/orders/editor.svelte.js';
	import { updateOrder } from '#lib/api/orders.js';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { sameValue } from '#lib/orders/merge.js';
	import { summary, ChecklistConflict, olderThanIntake, currentIntake } from './inspection.js';
	import ChecklistWizard from './ChecklistWizard.svelte';
	import type { TemplateChange } from './intake-template.js';

	let {
		uploadsBlocked,
		editor,
		device = '',
		brand = '',
		model = '',
		draft,
		templateChange,
		media,
		readonly = false,
		locked = false,
		onadd,
		ondraft
	}: {
		editor?: OrderEditor;
		device?: string;
		brand?: string;
		model?: string;
		draft?: Checklist | null;
		templateChange?: TemplateChange | null;
		media: Media;
		uploadsBlocked?: string;
		readonly?: boolean;
		locked?: boolean;
		onadd?: () => void;
		ondraft?: (value: Checklist | null, change: TemplateChange | null) => void;
	} = $props();
	let open = $state(false);
	let starting = $state(false);
	let order = $state.raw<Order>();
	const recentOutgoing = $derived(
		!!editor?.order.outgoing_checklist &&
			!olderThanIntake(editor.order.outgoing_checklist_stamp, editor.order.received_by?.at)
	);
	const current = $derived(
		recentOutgoing
			? editor?.order.outgoing_checklist
			: currentIntake(
					editor?.order.checklist ?? draft,
					editor?.order.checklist_stamp,
					editor?.order.received_by?.at
				)
	);
	const stats = $derived(current ? summary(current) : null);
	async function start() {
		layers.dismissPopups();
		if (editor) {
			starting = true;
			const saved = await editor.flush();
			starting = false;
			if (!saved) {
				toast.show({ message: 'Сохраните изменения заказа перед проверкой', tone: 'danger' });
				return;
			}
			order = editor.order;
		}
		open = true;
	}
	async function save(
		stage: 'intake' | 'outgoing',
		value: Checklist | null,
		replaceVersion?: number
	) {
		if (!editor || !order) return;
		const key = stage === 'intake' ? 'checklist' : 'outgoing_checklist';
		const stamp = stage === 'intake' ? 'checklist_stamp' : 'outgoing_checklist_stamp';
		const original = order;
		const ed = editor;
		const write = (expectedVersion: number) =>
			ed.run((version) => updateOrder(original.id, version, { [key]: value }), { expectedVersion });
		try {
			await write(replaceVersion ?? original.version);
		} catch (e) {
			if (!isConflict(e) || ed.order.version === original.version) throw e;
			const current = ed.order;
			if (
				!sameValue(current[key], original[key]) ||
				!sameValue(current[stamp], original[stamp]) ||
				!sameValue(original.received_by, current.received_by)
			)
				throw new ChecklistConflict(current);
			await write(current.version);
		}
	}
</script>

{#if !readonly || current || editor?.order.outgoing_checklist || editor?.order.checklist}
	<div class="entry">
		<Button
			icon={ListChecks}
			aria-label="Чек-лист"
			busy={starting}
			disabled={locked}
			onclick={start}>Чек-лист</Button
		>
		{#if current && stats}
			<span
				>{editor ? (recentOutgoing ? 'Выдача' : 'Приём') + ' · ' : ''}Проверено · {stats.checked} из {current
					.template.items.length}</span
			>
			{#if stats.defect}<strong>Дефекты · {stats.defect}</strong>{/if}
		{:else if editor?.order.checklist || editor?.order.outgoing_checklist}
			<span>Прошлое обращение</span>
		{/if}
	</div>
{/if}
{#if open}
	<ChecklistWizard
		{order}
		{draft}
		{templateChange}
		{ondraft}
		{media}
		{uploadsBlocked}
		deviceType={order?.device_type ?? device}
		brand={order?.brand ?? brand}
		model={order?.model ?? model}
		{readonly}
		{onadd}
		onclose={() => (open = false)}
		onsave={save}
	/>
{/if}

<style>
	.entry {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		flex-wrap: wrap;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	strong {
		color: var(--danger-text);
	}
</style>
