<!-- The editor of a document's template (plan 7.1, decision 11): out of the settings' layout, which has no
     room for three columns. Without «settings_manage» it only says who may change templates. Leaving with
     own changes not saved waits for them, as an order's card does; a conflict still undecided is asked
     about. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { documentName } from '#lib/print/print.svelte.js';
	import {
		closeTemplateEditor,
		createTemplateEditor,
		unsavedText,
		type TemplateEditor
	} from '#lib/templates/editor.svelte.js';
	import Editor from '#lib/templates/TemplateEditor.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();

	const t = ru.templates;
	const canEdit = $derived(app.can('settings_manage'));

	let editor = $state.raw<TemplateEditor | null>(null);
	// One editor per template shown: another document (or the screen left) saves the old one's changes.
	$effect(() => {
		const initial = data.template;
		const termsInfo = data.termsInfo;
		const user = data.me.user_id;
		const server = data.server;
		// Последующий отзыв права блокирует запись, сохраняя открытый черновик.
		if (!data.canEditAtLoad) return;
		const ed = untrack(() =>
			createTemplateEditor(initial, {
				termsInfo,
				can: () => app.can('settings_manage'),
				current: () => server === app.server && app.me.user_id === user,
				refreshAccess: () => app.refreshMe()
			})
		);
		editor = ed;
		return () => {
			if (editor === ed) editor = null;
			reply(false);
			closeTemplateEditor(ed);
		};
	});

	// «Шаблон изменили на другом компьютере» left undecided: own changes go only when asked.
	let asking = $state(false);
	let answer: ((leave: boolean) => void) | null = null;
	function ask(): Promise<boolean> {
		answer?.(false);
		asking = true;
		return new Promise((resolve) => (answer = resolve));
	}
	function reply(leave: boolean) {
		const a = answer;
		answer = null;
		asking = false;
		a?.(leave);
	}

	/** Own changes saved before the editor is left; false: stay (the toast or the question says why). */
	async function saved(ed: TemplateEditor): Promise<boolean> {
		if (ed.sheet && !(await ed.sheet.leave())) return false;
		if (editor !== ed || !ed.current) return false;
		if (!ed.unsaved) return true;
		const ok = await ed.leave(ask);
		if (!ok && editor === ed && ed.conflict === null)
			toast.show({ message: unsavedText(ed), tone: 'danger' });
		return ok;
	}

	// Any way out (a link, the document chosen above, the browser's «Назад») waits for the save, then goes
	// on. Closing or reloading the tab gets the browser's own question; the sign-in page is not held.
	leaveGuard<TemplateEditor>({
		editor: () => editor,
		unsaved: (ed) => ed.unsaved || !!ed.sheet?.active || !!ed.sheet?.starting,
		saved
	});
</script>

<svelte:head><title>{t.title} · {documentName(data.template.kind)}</title></svelte:head>

{#if !editor || (!canEdit && !editor.sheet?.active && !editor.unsaved)}
	<div class="locked">
		<h1>{t.title}</h1>
		<Callout tone="info">{t.noRight(ru.permissions.settings_manage.label)}</Callout>
	</div>
{:else}
	{#key editor}
		<Editor {editor} termsInfo={data.termsInfo} />
	{/key}
{/if}

<ConfirmDialog
	bind:open={() => asking, (v) => !v && reply(false)}
	title={t.conflictTitle}
	description={t.disputeText}
	cancelLabel={ru.order.disputeStay}
	confirmLabel={ru.order.disputeLeave}
	onconfirm={() => reply(true)}
/>

<style>
	.locked {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		max-width: 40rem;
		padding: var(--space-4) var(--space-6);
	}
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
</style>
