<!-- The dialogs of the order's actions, shared by the panel and the full card: «Выдать», «Вернуть в
     работу», «Принять по гарантии». -->
<script lang="ts">
	import type { Client } from '$api/Client';
	import type { MasterList } from './masters.js';
	import type { OrderPartsState } from './parts.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import type { OrderActions } from './actions.svelte.js';
	import DeleteOrderDialog from './DeleteOrderDialog.svelte';
	import IssueDialog from './IssueDialog.svelte';
	import ReturnToWorkDialog from './ReturnToWorkDialog.svelte';
	import WarrantyCaseDialog from './WarrantyCaseDialog.svelte';

	let {
		actions,
		parts,
		client,
		ondeleted,
		dictionaries
	}: {
		actions: OrderActions;
		parts: OrderPartsState | null;
		client: Client | null;
		ondeleted: () => void;
		dictionaries: { masters: MasterList; warranty: string[]; work_done: string[] };
	} = $props();
</script>

{#if actions.deleteOpen && actions.editor && parts}
	<DeleteOrderDialog
		bind:open={actions.deleteOpen}
		items={[{ ...actions.editor.order, client_name: client?.full_name }]}
		prepare={() => actions.prepareDelete(parts!)}
		onresult={(deleted) => {
			if (deleted) {
				actions.deleteOpen = false;
				ondeleted();
			}
		}}
	/>
{/if}

<IssueDialog
	bind:open={actions.issueOpen}
	issuedNotice={actions.issuedNotice}
	order={actions.editor?.current ?? null}
	clientName={client?.id === actions.editor?.current.client_id ? client?.full_name : undefined}
	partWarranty={actions.editor?.partWarranty.text}
	paid={actions.paid}
	paymentError={actions.payments?.loading ? null : actions.payments?.error}
	onretry={() => actions.payments?.load()}
	{dictionaries}
	defaultWarranty={app.settings.default_warranty}
	onissue={(values) => actions.issue(values)}
/>
<ReturnToWorkDialog
	bind:open={actions.returnOpen}
	order={actions.editor?.order ?? null}
	statuses={actions.backToWork}
	onreturn={(id) => actions.returnToWork(id)}
/>
<WarrantyCaseDialog
	bind:open={actions.warrantyOpen}
	order={actions.editor?.order ?? null}
	onprepare={async () => (await actions.editor?.flush()) ?? false}
	onreview={(fresh) => actions.editor?.receive(fresh)}
	onaccept={(c, version) => actions.acceptWarranty(c, version)}
/>
