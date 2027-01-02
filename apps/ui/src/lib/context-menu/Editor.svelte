<script lang="ts">
	import Download from '@lucide/svelte/icons/download';
	import Upload from '@lucide/svelte/icons/upload';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import { onDestroy, untrack } from 'svelte';
	import type { Status } from '$api/Status';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { trackQueue } from '#lib/app/session-reset.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { downloadText } from '#lib/platform/download.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { defaults } from './catalog.js';
	import { menuDraft, menuProfile, sectionOptions } from './editor.js';
	import {
		isSection,
		menuShortcutConflict,
		parseProfile,
		PROFILE_LIMIT,
		type MenuProfile,
		type MenuSection,
		type MenuEntry
	} from './model.js';
	import { LocalMenuConflict, menuPreferences } from './preferences.svelte.js';
	import EditorSection from './EditorSection.svelte';

	let {
		userId,
		statuses,
		requested
	}: { userId: number | null; statuses: Status[]; requested: string | null } = $props();
	let section = $derived<MenuSection>(requested && isSection(requested) ? requested : 'orders');
	let menus = $state(menuDraft(menuPreferences.profile));
	let selected = $state<Partial<Record<MenuSection, MenuEntry>>>({});
	let original = $state.raw(menuPreferences.profile);
	let baseline = $state(untrack(() => JSON.stringify(menuProfile(menus))));
	const draft = $derived(menuProfile(menus));
	const shortcutIssue = $derived(menuShortcutConflict(draft));
	const dirty = $derived(JSON.stringify(draft) !== baseline);
	let busy = $state<'save' | 'import' | 'load' | null>(null);
	let conflict = $state<LocalMenuConflict | ApiError | null>(null);
	let message = $state('');
	let saved = $state(false);
	let replaceUnreadable = $state(false);
	let fileInput: HTMLInputElement;
	let pending = $state.raw<MenuProfile | null>(null);
	let leave = $state<((discard: boolean) => void) | null>(null);

	function askLeave() {
		if (busy || leave) return Promise.resolve(false);
		if (!dirty) return Promise.resolve(true);
		return new Promise<boolean>((resolve) => {
			leave = resolve;
		});
	}
	leaveGuard({
		editor: () => menuPreferences,
		unsaved: () => dirty,
		skip: ({ to, from }) => !!to && to.url.pathname === from?.url.pathname,
		saved: askLeave
	});
	const forget = trackQueue({
		beforeSessionEnd: askLeave,
		unsaved: () => false,
		flush: async () => true,
		discard: () => finishLeave(false)
	});
	onDestroy(() => {
		forget();
		finishLeave(false);
	});

	function finishLeave(discard: boolean) {
		if (discard) restore(menuPreferences.profile);
		leave?.(discard);
		leave = null;
	}

	function restore(profile: MenuProfile) {
		original = profile;
		menus = menuDraft(profile);
		selected = {};
		baseline = JSON.stringify(menuProfile(menus));
		message = '';
		conflict = null;
		saved = false;
	}

	// При переходе по прямой ссылке общие настройки могут загрузиться уже после открытия страницы.
	$effect(() => {
		const profile = menuPreferences.profile;
		if (menuPreferences.loading || menuPreferences.error) return;
		untrack(() => {
			if (!busy && !dirty && profile !== original) restore(profile);
		});
	});

	async function reload() {
		if (busy) return;
		busy = 'load';
		await menuPreferences.load(userId);
		if (!menuPreferences.error) restore(menuPreferences.profile);
		busy = null;
	}

	function reason(error: unknown) {
		if (error instanceof ApiError) return errorReason(error);
		return error instanceof Error ? error.message : 'Не удалось обработать настройки.';
	}

	async function save(confirmed = false) {
		if (busy || conflict) return;
		if (menuPreferences.unreadable && !confirmed) {
			replaceUnreadable = true;
			return;
		}
		busy = 'save';
		message = '';
		try {
			await menuPreferences.save(draft, confirmed);
			original = menuPreferences.profile;
			baseline = JSON.stringify(draft);
			saved = true;
		} catch (error) {
			if (error instanceof LocalMenuConflict || (error instanceof ApiError && error.status === 409))
				conflict = error;
			else message = reason(error);
		} finally {
			busy = null;
		}
	}

	function applyImport() {
		if (!pending) return;
		menus = menuDraft(pending);
		selected = {};
		pending = null;
		saved = false;
	}

	async function readFile(event: Event & { currentTarget: HTMLInputElement }) {
		const file = event.currentTarget.files?.[0];
		event.currentTarget.value = '';
		if (!file || busy) return;
		busy = 'import';
		message = '';
		try {
			if (file.size > PROFILE_LIMIT) throw new Error('Размер файла превышает 256 КиБ.');
			pending = parseProfile(await file.text(), false);
			if (!dirty) applyImport();
		} catch (error) {
			message = reason(error);
		} finally {
			busy = null;
		}
	}

	function exportFile() {
		message = '';
		try {
			const raw = JSON.stringify(draft);
			parseProfile(raw, false);
			downloadText('MyWork-context-menus.json', raw);
		} catch (error) {
			message = reason(error);
		}
	}

	function reset() {
		menus.items[section] = structuredClone(defaults[section]);
		menus.custom = menus.custom.filter((value) => value !== section);
		delete selected[section];
		message = '';
		saved = false;
	}
</script>

<header>
	<div>
		<div class="title">
			<h1>Контекстные меню</h1>
			<HelpHint
				title="Контекстные меню"
				text={[
					'Щёлкните правой кнопкой мыши по записи или выберите строку и нажмите Shift+F10. Команда действует только на эту запись. Для отмеченных строк есть отдельная панель внизу.',
					'Чтобы подготовить сообщение, выберите «Заказы» и откройте «Скопировать для клиента». Отредактируйте текст и вставьте нужные поля. При копировании MyWork подставит данные выбранного заказа.',
					'Можно добавить пароль устройства и комментарии. Чтобы проверить текст перед вставкой в мессенджер, включите «Показывать перед копированием».',
					'Сохраните изменения. В меню появятся только команды, доступные вам для выбранной записи. Кнопка «Сбросить раздел» вернёт исходный набор команд.'
				]}
			/>
		</div>
		<p>
			{menuPreferences.mode === 'server'
				? 'Личные настройки на сервере'
				: menuPreferences.mode === 'legacy'
					? 'Сервер не поддерживает личные меню. Изменения хранятся на этом компьютере.'
					: 'Настройки на этом компьютере'}
		</p>
	</div>
	<div class="tools">
		<input
			hidden
			type="file"
			aria-label="Файл меню"
			accept=".json,application/json"
			bind:this={fileInput}
			onchange={readFile}
		/>
		<Button
			icon={Upload}
			size="sm"
			disabled={!!busy || menuPreferences.loading}
			onclick={() => fileInput.click()}>Импорт</Button
		>
		<Button
			icon={Download}
			size="sm"
			disabled={!!busy || menuPreferences.loading}
			onclick={exportFile}>Экспорт</Button
		>
		<Button
			variant="primary"
			busy={busy === 'save'}
			disabled={!!busy ||
				(!dirty && !menuPreferences.unreadable) ||
				!!conflict ||
				!!shortcutIssue ||
				menuPreferences.loading ||
				!!menuPreferences.error}
			onclick={() => void save()}>Сохранить</Button
		>
	</div>
</header>

{#if menuPreferences.loading}
	<p role="status">Загружаем меню…</p>
{:else}
	{#if menuPreferences.error || conflict}
		<Callout tone="danger">
			{menuPreferences.error ||
				(conflict instanceof LocalMenuConflict
					? conflict.message
					: 'Меню изменены на другом рабочем месте.')}
			{#if dirty}
				Черновик можно экспортировать. При загрузке он будет заменён.{/if}
			<div class="retry">
				<Button size="sm" onclick={reload} disabled={!!busy}
					>{conflict instanceof LocalMenuConflict
						? 'Загрузить с компьютера'
						: conflict
							? 'Загрузить с сервера'
							: 'Повторить загрузку'}</Button
				>
			</div>
		</Callout>
	{:else if menuPreferences.unreadable}
		<Callout tone="warning">
			Не удалось прочитать сохранённые меню. Возможно, они созданы в более новой версии MyWork.
			Сейчас действуют стандартные команды. Сохранение заменит прежние настройки всех разделов.
		</Callout>
	{/if}
	{#if message}
		<Callout tone="danger">{message}</Callout>
	{:else if shortcutIssue}
		<Callout tone="danger">{shortcutIssue.message}</Callout>
	{:else if saved && !dirty}
		<p class="success" role="status">Меню сохранены</p>
	{/if}
	<div class="bar" inert={!!busy}>
		<div class="choose">
			<Select
				ariaLabel="Раздел меню"
				items={sectionOptions}
				bind:value={
					() => section,
					(value) => {
						if (value) section = value;
					}
				}
			/>
		</div>
		<Button
			size="sm"
			variant="ghost"
			icon={RotateCcw}
			disabled={!draft.sections[section]}
			onclick={reset}>Сбросить раздел</Button
		>
		{#if dirty}<p role="status">Есть несохранённые изменения</p>{/if}
	</div>
	<div inert={!!busy}>
		{#key menus.items[section]}
			<EditorSection
				{section}
				{statuses}
				bind:items={menus.items[section]}
				bind:selected={selected[section]}
			/>
		{/key}
	</div>
{/if}

<ConfirmDialog
	bind:open={replaceUnreadable}
	title="Заменить сохранённые меню?"
	description="Текущая настройка всех разделов заменит меню, которые не удалось прочитать. Отменить замену нельзя."
	confirmLabel="Заменить меню"
	onconfirm={() => save(true)}
/>

<ConfirmDialog
	bind:open={
		() => leave !== null,
		(open) => {
			if (!open) finishLeave(false);
		}
	}
	title="Уйти из настроек меню?"
	description="Несохранённые изменения во всех разделах будут потеряны."
	confirmLabel="Уйти без сохранения"
	cancelLabel="Остаться"
	onconfirm={() => finishLeave(true)}
/>

<ConfirmDialog
	bind:open={
		() => pending !== null,
		(open) => {
			if (!open) pending = null;
		}
	}
	title="Загрузить меню из файла?"
	description="Файл заменит несохранённые изменения во всех разделах. Меню изменятся после сохранения."
	confirmLabel="Заменить черновик"
	onconfirm={applyImport}
/>

<style>
	header,
	.bar,
	.tools {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	header {
		justify-content: space-between;
		position: sticky;
		top: 0;
		z-index: var(--z-sticky);
		background: var(--bg);
		padding-bottom: var(--space-1);
	}
	.tools {
		min-width: 0;
	}
	.title {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	h1 {
		font-size: var(--text-xl);
		font-weight: 600;
		margin: 0;
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.success {
		color: var(--success-text);
	}
	.choose {
		min-width: 0;
		flex: 0 1 16rem;
	}
	.retry {
		margin-top: var(--space-2);
	}
</style>
