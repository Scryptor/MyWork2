<!-- «Точки» (spec 6.7): the service points — the same list as «Статусы», without kind or colour. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import type { ServicePoint } from '$api/ServicePoint';
	import type { ServicePointPatch } from '$api/ServicePointPatch';
	import {
		createServicePoint,
		listServicePoints,
		reorderServicePoints,
		servicePointUsage,
		updateServicePoint
	} from '#lib/api/catalogs.js';
	import { app } from '#lib/app/context.svelte.js';
	import { resolve } from '$app/paths';
	import { countLabel as countOf } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { createAddForm } from '#lib/settings/add-form.svelte.js';
	import CatalogRows from '#lib/settings/CatalogRows.svelte';
	import { createNamedCatalog } from '#lib/settings/named-catalog.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.points;
	const catalog = createNamedCatalog<ServicePoint, string, ServicePointPatch>(
		{
			list: () => listServicePoints(true),
			usage: servicePointUsage,
			add: createServicePoint,
			update: updateServicePoint,
			reorder: reorderServicePoints
		},
		() => app.refreshCatalogs(),
		() => app.can('settings_manage')
	);
	const readonly = $derived(!app.can('settings_manage'));
	const countLabel = (n: number) => ru.dictionaries.countIn(countOf(n, ru.dictionaries.inOrders));

	onMount(() => void catalog.load());

	const fail = (message: string) => toast.show({ message, tone: 'danger' });
	let addInput = $state<HTMLInputElement | null>(null);
	const form = createAddForm(catalog.add);

	async function patch(id: number, p: ServicePointPatch) {
		const error = await catalog.update(id, p);
		if (error) fail(error);
	}

	let point = $state.raw<ServicePoint | null>(null);
	let address = $state('');
	let hours = $state('');
	let phone = $state('');
	let saving = $state(false);
	let detailsError = $state<string | null>(null);

	function openDetails(row: ServicePoint) {
		point = row;
		address = row.address;
		hours = row.hours;
		phone = row.phone;
		detailsError = null;
	}

	async function saveDetails() {
		if (!point || readonly || saving) return;
		const patch: ServicePointPatch = {};
		if (point.address !== address.trim()) patch.address = address.trim();
		if (point.hours !== hours.trim()) patch.hours = hours.trim();
		if (point.phone !== phone.trim()) patch.phone = phone.trim();
		saving = true;
		try {
			detailsError = Object.keys(patch).length ? await catalog.update(point.id, patch) : null;
			if (!detailsError) point = null;
		} finally {
			saving = false;
		}
	}

	$effect(() => {
		if (point && !readonly) return submitShortcut(() => void saveDetails());
	});

	const nothing = $derived(!catalog.loading && !catalog.loadError && catalog.rows.length === 0);
</script>

<div class="heading">
	<h1 class="title">{ru.settings.points}</h1>
	<HelpHint title={ru.settings.points} text={ru.help.points} />
</div>

{#if readonly}<Callout tone="info">{ru.settings.readOnly}</Callout>{/if}

<Card>
	<div class="body">
		<p class="note">
			{t.hint}
			<a href={resolve('settings/orders')}>{t.defaultPoint}</a>
		</p>

		{#if !readonly}
			<form
				onsubmit={(e) => {
					e.preventDefault();
					if (!readonly) void form.submit();
				}}
			>
				<TextInput
					ariaLabel={t.add}
					placeholder={t.add}
					autocomplete="off"
					error={form.error}
					bind:ref={addInput}
					bind:value={form.text}
				/>
			</form>
		{/if}

		{#if catalog.loadError}
			<Callout tone="danger">
				{t.loadFailed}: {catalog.loadError}
				{#snippet actions()}
					<Button size="sm" onclick={() => void catalog.load()}>{ru.common.retry}</Button>
				{/snippet}
			</Callout>
		{/if}
		{#if catalog.loading && catalog.rows.length === 0}
			<Skeleton height="2rem" />
		{:else if nothing}
			<EmptyState title={t.empty} />
		{:else}
			<CatalogRows
				kind="point"
				onduplicate={form.adding || form.text
					? undefined
					: (row) => {
							if (form.adding || form.text) return;

							form.text = row.label;
							addInput?.focus();
							addInput?.select();
						}}
				rows={catalog.rows}
				columns={[{ id: 'details', title: t.details, width: 'max-content' }]}
				{countLabel}
				{readonly}
				onrename={(id, label) => void patch(id, { name: label })}
				onarchive={(id, archived) => void patch(id, { archived })}
				onreorder={async (ids) => {
					const error = await catalog.reorder(ids);
					if (error) fail(error);
				}}
			>
				{#snippet extra(id)}
					{@const row = catalog.items.find((item) => item.id === id)}
					{#if row}
						<span style:grid-area="details">
							<Button
								size="sm"
								aria-label={t.detailsTitle(row.name)}
								onclick={() => openDetails(row)}>{t.details}</Button
							>
						</span>
					{/if}
				{/snippet}
			</CatalogRows>
		{/if}
	</div>
</Card>

<Dialog
	bind:open={
		() => point !== null,
		(open) => {
			if (!open) point = null;
		}
	}
	title={point ? t.detailsTitle(point.name) : t.details}
	description={t.detailsHint}
	dismissible={!saving}
>
	<form
		class="details"
		onsubmit={(e) => {
			e.preventDefault();
			void saveDetails();
		}}
	>
		<TextInput label={t.address} disabled={readonly || saving} bind:value={address} />
		<TextInput label={t.hours} disabled={readonly || saving} bind:value={hours} />
		<TextInput label={t.phone} disabled={readonly || saving} bind:value={phone} />
		{#if detailsError}<Callout tone="danger">{detailsError}</Callout>{/if}
		<div class="actions">
			<Button onclick={() => (point = null)} disabled={saving}
				>{readonly ? ru.common.close : ru.common.cancel}</Button
			>
			{#if !readonly}<Button type="submit" variant="primary" busy={saving}>{t.save}</Button>{/if}
		</div>
	</form>
</Dialog>

<style>
	.details {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	.heading {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.title {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-3);
	}
	.note {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.note a {
		color: var(--accent-text);
	}
</style>
