<script lang="ts">
	import { app } from '#lib/app/context.svelte.js';
	import Card from '#lib/ui/Card.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	let busy = $state(false),
		confirmOff = $state(false);
	async function save(on?: boolean) {
		if (busy) return;
		busy = true;
		try {
			await app.refreshLabels(on);
		} finally {
			busy = false;
		}
	}
</script>

{#if app.labelsSupported && app.can('settings_manage')}
	<Card>
		<div class="setting">
			<Switch
				label="Раздел «Этикетки»"
				help="Включает термопечать для мастерской. Доступ к разделу определяется правами роли. Обычная печать документов остаётся доступной."
				disabled={busy || !app.labelsLoaded}
				bind:checked={
					() => app.labelsEnabled,
					(on) => {
						if (on) void save(true);
						else confirmOff = true;
					}
				}
			/>
			<div class="note">
				{app.labelsEnabled
					? 'В настольной программе откройте «Этикетки → Принтеры». Выберите принтер с драйвером, подключите GoDEX напрямую или запустите эмулятор. Общий доступ включается для каждого принтера отдельно.'
					: 'Включите для всей мастерской. Сотрудникам откроются макеты и термопечать согласно правам роли.'}
			</div>
			{#if app.labelsError}
				<Callout tone="warning">{app.labelsError}</Callout>
				<Button disabled={busy} onclick={() => void save()}>Проверить состояние</Button>
			{/if}
		</div>
	</Card>
	<ConfirmDialog
		bind:open={confirmOff}
		title="Выключить этикетки для всей мастерской?"
		description="MyWork снимет ожидающие задания. Переданные принтеру данные отозвать нельзя. Шаблоны и история сохранятся."
		confirmLabel="Выключить раздел"
		onconfirm={() => save(false)}
	/>
{/if}

<style>
	.setting {
		display: grid;
		justify-items: start;
		gap: var(--space-2);
	}
	.note {
		color: var(--text-3);
		font-size: var(--text-sm);
		max-width: 78ch;
	}
</style>
