<!-- The client panel (spec 6.6): the client's fields saved by themselves, «Похожие клиенты», the client's
     orders (each opens the order panel over this one, with «← к клиенту») and «Новый заказ». On a phone it
     fills the screen. Which client is open lives in the address of «Клиенты». -->
<script lang="ts">
	import Merge from '@lucide/svelte/icons/merge';
	import Phone from '@lucide/svelte/icons/phone';
	import Plus from '@lucide/svelte/icons/plus';
	import UsersRound from '@lucide/svelte/icons/users-round';
	import { untrack } from 'svelte';
	import type { Client } from '$api/Client';
	import type { ClientListItem } from '$api/ClientListItem';
	import { listDictionary } from '#lib/api/catalogs.js';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { getClient, mergedClient, similarClients } from '#lib/api/clients.js';
	import { app } from '#lib/app/context.svelte.js';
	import { PhoneDefault } from '#lib/settings/phone-default.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { countLabel, dialNumber, displayName, formatPhone } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import ClientDevices from '#lib/devices/ClientDevices.svelte';
	import DeviceList from '#lib/devices/DeviceList.svelte';
	import { deviceWindow } from '#lib/devices/history.svelte.js';
	import { intake } from '#lib/intake/intake.svelte.js';
	import { orderPanel, type PanelOptions } from '#lib/orders/panel.svelte.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import SlideOver from '#lib/ui/SlideOver.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import ClientFields from './ClientFields.svelte';
	import ClientFiles from './ClientFiles.svelte';
	import WorkFolder from '#lib/orders/WorkFolder.svelte';
	import ClientOrders from './ClientOrders.svelte';
	import { phonesText } from './columns.js';
	import {
		clientFieldErrors,
		clientTitle,
		clientUnsavedText,
		closeClientEditor,
		createClientEditor,
		type ClientEditor
	} from './editor.svelte.js';
	import MergePicker from './MergePicker.svelte';
	import { onClientChanged } from './events.js';
	import { openClientId } from './view.js';

	let {
		clientId,
		showDevices = false,
		showSimilar = false,
		orderBack,
		onclose,
		onopenclient,
		onchanged,
		onmerge
	}: {
		/** The client open (from the address); null: the panel is closed. */
		clientId: number | null;
		showDevices?: boolean;
		showSimilar?: boolean;
		/** «← к клиенту» of an order opened from here: back to this client as the list shows it now. */
		orderBack: (id: number) => NonNullable<PanelOptions['back']>;
		/** The panel asks to be closed; its edits are saved by then. */
		onclose: () => void;
		/** A similar client clicked: their panel. */
		onopenclient: (id: number) => void;
		/** Every answer of the server about the client: the list catches up. */
		onchanged?: (c: Client) => void;
		/** «Объединить с…» / «Объединить с этим»: the clients to merge (this one and the other). */
		onmerge?: (ids: number[], counts?: Record<number, number>) => void;
	} = $props();

	const t = ru.client;
	const phoneDefault = new PhoneDefault(() => app.settings.phone_country);
	let fields = $state<ReturnType<typeof ClientFields> | null>(null);

	/** The client shown, one editor per client; another client gets a new one. */
	let editor = $state.raw<ClientEditor | null>(null);
	let loadError = $state<string | null>(null);
	/** The client is not there: deleted, or merged into another. Asking again cannot help. */
	let gone = $state(false);
	let successor = $state.raw<Client | null>(null);
	let sources = $state.raw<string[]>([]);
	let similar = $state.raw<ClientListItem[]>([]);
	let similarState = $state<'loading' | 'done' | 'failed'>('loading');
	let similarExpanded = $derived(showSimilar || similar.length === 1);

	const client = $derived(editor?.client ?? null);
	let devicesSection = $state<HTMLElement | null>(null);
	// Переход из меню расходуется один раз, даже если автосохранение обновляет карточку.
	let devicesRequestedFor = $derived(showDevices ? clientId : null);
	$effect(() => {
		if (devicesRequestedFor !== null && devicesRequestedFor === client?.id && devicesSection) {
			devicesRequestedFor = null;
			devicesSection.focus({ preventScroll: true });
			devicesSection.scrollIntoView({ block: 'nearest' });
		}
	});
	const canEdit = $derived(app.can('clients_edit') || app.can('orders_edit'));
	const canIntake = $derived(app.can('orders_create'));
	const canMerge = $derived(app.can('clients_merge') && onmerge !== undefined);
	let picking = $state(false);
	const errors = $derived(clientFieldErrors(editor?.autosave.error ?? null));
	const mainPhone = $derived(client?.phones[0]?.phone ?? '');
	const canCall = $derived(display.phone && !!mainPhone);
	const compact = $derived(display.phone && display.value.layoutWidth < 320);
	const wide = $derived(display.cardColumns);
	// Оставляем слева место для меню и выбора следующего клиента по имени.
	const listSpace = $derived(display.value.layout === 'rail' ? 17 : 27);
	const width = $derived(
		wide ? Math.min(68, Math.max(50, display.value.layoutWidth / 16 - listSpace)) : undefined
	);
	const title = $derived(client ? clientTitle(client) : t.number(clientId ?? 0));

	$effect(() =>
		onClientChanged((saved) => {
			editor?.receive(saved);
			onchanged?.(saved);
		})
	);

	// «Откуда узнали», asked again at every opening: settings may have changed.
	const isOpen = $derived(clientId !== null);
	$effect(() => {
		if (!isOpen) return;
		let current = true;
		listDictionary('client_source').then(
			(items) => {
				if (current) sources = items.map((d) => d.value);
			},
			() => {
				// Without it the field still takes any text.
			}
		);
		return () => {
			current = false;
		};
	});

	let token = 0;
	$effect(() => {
		const id = clientId;
		untrack(() => void load(id));
	});

	async function load(id: number | null) {
		const mine = ++token;
		successor = null;
		if (id === null) {
			swap(null);
			loadError = null;
			gone = false;
			return;
		}
		if (editor?.client.id === id) return;
		void phoneDefault.refresh(true);
		loadError = null;
		gone = false;
		similar = [];
		// The client before is not shown while the next one loads.
		swap(null);
		try {
			const c = await getClient(id);
			if (mine !== token) return;
			swap(createClientEditor(c, { emit: (saved) => onchanged?.(saved) }));
		} catch (e) {
			if (mine !== token) return;
			swap(null);
			if (e instanceof ApiError && e.code === 'not_found') {
				try {
					const next = await mergedClient(id);
					if (mine === token) successor = next;
				} catch (why) {
					if (mine !== token) return;
					gone = why instanceof ApiError && why.code === 'not_found';
					loadError = errorMessage(why);
				}
			} else loadError = errorMessage(e);
		}
	}

	function swap(next: ClientEditor | null) {
		const old = editor;
		editor = next;
		// What was typed is still saved; a failure is told.
		if (old) closeClientEditor(old);
	}

	// «Похожие клиенты»: when the client opens and after the name or a phone is saved.
	const similarKey = $derived(
		client ? JSON.stringify([client.id, client.full_name, client.phones]) : null
	);
	$effect(() => {
		const key = similarKey;
		const id = client?.id;
		if (key === null || id === undefined) return;
		let current = true;
		similarState = 'loading';
		similarClients(id).then(
			(list) => {
				if (!current) return;
				similar = list.filter((s) => s.id !== id);
				similarState = 'done';
			},
			() => {
				if (!current) return;
				similar = [];
				similarState = 'failed';
			}
		);
		return () => {
			current = false;
		};
	});

	/** Own edits saved; a failure is told and the panel stays (its indicator offers «Повторить»). */
	async function saved(ed: ClientEditor): Promise<boolean> {
		if (editor === ed) fields?.finishPhones();
		if (!ed.unsaved) return true;
		const ok = await ed.flush();
		if (!ok && editor === ed) toast.show({ message: clientUnsavedText(ed), tone: 'danger' });
		return ok;
	}

	/** Before another client is shown or the panel closes: own edits are saved; false keeps the panel. */
	export function leave(): Promise<boolean> {
		return editor ? saved(editor) : Promise.resolve(true);
	}

	/** The client was changed by a merge: shown again as the server has it. */
	export function reload(): void {
		const id = clientId;
		swap(null);
		void load(id);
	}

	async function close() {
		if (await leave()) onclose();
	}

	// Any way out of this client (a link, the menu, Ctrl K, another `?client=`, the browser's «Назад»)
	// waits for the save too and then goes on, as the order card does. Closing or reloading the tab with
	// unsaved changes gets the browser's own question. The sign-in page is not held: without a session
	// nothing can be saved. The list's own changes (filter, sort) keep this client open: nothing to wait.
	leaveGuard<ClientEditor>({
		editor: () => editor,
		unsaved: (ed) => ed.unsaved || !!fields?.hasPhoneEdit(),
		saved,
		skip: (nav, ed) => {
			const to = nav.to?.url;
			return (
				!!to &&
				!nav.willUnload &&
				to.pathname === nav.from?.url.pathname &&
				openClientId(to.searchParams) === ed.client.id
			);
		}
	});
	// The screen goes: what is typed is still sent, a failure is told.
	$effect(
		() => () =>
			untrack(() => {
				if (editor) closeClientEditor(editor);
			})
	);

	function openOrder(id: number) {
		const c = client;
		if (!c) return;
		void orderPanel.open(id, { back: orderBack(c.id) });
	}
</script>

{#snippet footer()}
	<div class="actions" class:compact>
		{#if canCall}
			{#if compact}
				<Button
					class="call"
					href="tel:{dialNumber(mainPhone, client?.phones[0]?.country)}"
					icon={Phone}
					aria-label={ru.order.call}
				/>
			{:else}
				<Button
					size="sm"
					href="tel:{dialNumber(mainPhone, client?.phones[0]?.country)}"
					icon={Phone}>{ru.order.call}</Button
				>
			{/if}
		{/if}
		{#if canMerge}
			{#if display.phone}
				<IconButton
					label={t.mergeWith}
					icon={Merge}
					variant="secondary"
					onclick={() => (picking = true)}
				/>
			{:else}
				<Button icon={Merge} onclick={() => (picking = true)}>{t.mergeWith}</Button>
			{/if}
		{/if}
		{#if client && canIntake}
			<Button
				class="new-order"
				variant="primary"
				size={display.phone ? 'sm' : 'md'}
				icon={compact ? undefined : Plus}
				onclick={() => intake.open({ clientId: client.id })}>{t.newOrder}</Button
			>
		{/if}
	</div>
{/snippet}

<SlideOver
	grouped
	{width}
	bind:open={() => clientId !== null, (v) => !v && void close()}
	{title}
	footer={client && (canCall || canMerge || canIntake) ? footer : undefined}
>
	{#snippet actions()}
		{#if client && clientId === client.id && app.can('clients_view')}
			{#key client.id}
				<WorkFolder kind="client" id={client.id} {client} />
			{/key}
		{/if}
	{/snippet}
	{#snippet header()}
		{#if client && editor}
			<p class="meta num">
				<span>{t.number(client.id)}</span>
				{#if mainPhone && !display.phone}
					<a class="phone" href="tel:{dialNumber(mainPhone, client?.phones[0]?.country)}">
						<Phone size={14} aria-hidden="true" />{formatPhone(
							mainPhone,
							client?.phones[0]?.country
						)}
					</a>
				{/if}
				{#if client.blacklisted}<Badge tone="danger">{t.blacklisted}</Badge>{/if}
				<SaveIndicator {editor} />
			</p>
		{/if}
	{/snippet}

	<div class:wide={wide && !!client} class="content">
		{#if editor && client}
			{@const ed = editor}
			{@const owner = client.id}
			{#key ed}
				<div class="info">
					{#if similar.length > 0}
						<Card padding="none">
							<Disclosure
								title={t.similar(similar.length)}
								icon={UsersRound}
								bind:expanded={similarExpanded}
							>
								<p class="hint">{t.similarHint}</p>
								<ul class="similar">
									{#each similar as s (s.id)}
										<li>
											<button type="button" class="link" onclick={() => onopenclient(s.id)}>
												<span>{displayName(s.full_name) || t.noName}</span>
												<span class="muted num"
													>{[phonesText(s.phones), countLabel(s.orders_count, ru.orders.forms)]
														.filter(Boolean)
														.join(' · ')}</span
												>
											</button>
											{#if canMerge}
												<Button
													size="sm"
													variant="ghost"
													onclick={() => onmerge?.([client.id, s.id], { [s.id]: s.orders_count })}
													>{t.mergeWithThis}</Button
												>
											{/if}
										</li>
									{/each}
								</ul>
							</Disclosure>
						</Card>
					{:else if showSimilar}
						<p class="hint" role="status">
							{similarState === 'loading'
								? 'Ищем похожих клиентов…'
								: similarState === 'failed'
									? 'Не удалось проверить похожих клиентов'
									: 'Похожих клиентов нет'}
						</p>
					{/if}
					<ClientFields
						bind:this={fields}
						defaultCountry={phoneDefault.country}
						onaddphone={() => void phoneDefault.refresh()}
						client={ed.client}
						autosave={ed.autosave}
						{sources}
						{errors}
						readonly={!canEdit}
						conflicts={ed.conflicts}
						flashed={ed.flashed}
						onkeep={(f) => ed.keep(f)}
						ontake={(f) => ed.take(f)}
						onflashend={(f) => ed.endFlash(f)}
					/>
					{#if !wide}
						<div bind:this={devicesSection} tabindex="-1">
							<DeviceList
								title={ru.devices.clientDevices}
								clientId={owner}
								onopenorder={openOrder}
								onopen={(d) =>
									deviceWindow.open({ id: d.anchor_id, clientId: owner, onopen: openOrder })}
								onpick={canIntake
									? (device) => intake.open({ clientId: owner, device })
									: undefined}
							/>
						</div>
					{/if}
					<ClientOrders clientId={client.id} onopen={openOrder} />
					{#if app.can('clients_view')}
						<ClientFiles clientId={client.id} />
					{/if}
				</div>
				{#if wide}
					<div class="catalog" bind:this={devicesSection} tabindex="-1">
						<Card padding="sm">
							<ClientDevices
								clientId={owner}
								onopen={openOrder}
								onpick={canIntake
									? (device) => intake.open({ clientId: owner, device })
									: undefined}
							/>
						</Card>
					</div>
				{/if}
			{/key}
		{:else if successor}
			{@const next = successor}
			<Callout tone="info" title={t.mergedTitle}>
				{t.movedTo(displayName(next.full_name) || t.noName, next.id)}
				{#snippet actions()}
					<Button size="sm" onclick={() => onopenclient(next.id)}>{t.goToClient}</Button>
				{/snippet}
			</Callout>
		{:else if gone}
			<Callout tone="info" title={t.gone}>{t.goneHint}</Callout>
		{:else if loadError}
			<Callout tone="danger" title={t.loadFailed}>
				{loadError}
				{#snippet actions()}
					<Button size="sm" onclick={() => void load(clientId)}>{ru.common.retry}</Button>
				{/snippet}
			</Callout>
		{:else}
			<div class="loading" aria-busy="true">
				<Skeleton height="2.5rem" />
				<Skeleton height="4rem" />
				<Skeleton height="2.5rem" width="80%" />
			</div>
		{/if}
	</div>
</SlideOver>

{#if client && canMerge}
	<MergePicker
		bind:open={picking}
		clientId={client.id}
		onpick={(id, count) => onmerge?.([client.id, id], { [id]: count })}
	/>
{/if}

<style>
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		overflow-wrap: anywhere;
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.content,
	.info {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.wide {
		display: grid;
		grid-template-columns: minmax(0, 24rem) minmax(0, 1fr);
		align-items: start;
	}
	.catalog {
		position: sticky;
		top: 0;
	}
	.phone {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--accent-text);
		text-decoration: none;
	}
	.phone:hover {
		text-decoration: underline;
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.hint {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.similar {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.similar li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
	}
	.similar li + li {
		border-top: 1px solid var(--border);
		padding-top: var(--space-1);
	}
	.link {
		display: inline-flex;
		flex: 1 1 11rem;
		flex-direction: column;
		justify-content: center;
		min-width: 0;
		overflow-wrap: anywhere;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--accent-text);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.link:hover {
		text-decoration: underline;
	}
	.muted {
		color: var(--text-3);
	}
	.actions {
		display: flex;
		align-items: center;
		width: 100%;
		min-width: 0;
		gap: var(--space-2);
	}
	.compact {
		gap: var(--space-1);
	}
	.actions :global(.call) {
		width: var(--control-md);
		padding-inline: 0;
	}
	.actions :global(.new-order) {
		min-width: 0;
		margin-inline-start: auto;
	}
	@media (pointer: coarse) {
		.link,
		.phone {
			min-height: var(--control-md);
		}
	}
</style>
