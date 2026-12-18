<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import type { Selection, VpsStatus, Endpoint } from '#lib/platform/vps.js';
	import { supportId, trace, withOperation } from '#lib/support/journal.js';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Choices from './AddressChoice.svelte';
	import { AddressChoice, mayChange, savedEndpoint, type ChangeKind } from './access.svelte.js';
	let {
		status,
		busy,
		submit,
		uncertain
	}: {
		status: VpsStatus;
		busy: boolean;
		submit: (value: Selection) => Promise<void>;
		uncertain: boolean;
	} = $props();
	const t = ru.vps;
	const h = $derived(status.https);
	const check = $derived(status.inspection);
	const migration = $derived(h?.deadline != null);
	let choice = $state.raw<AddressChoice>();
	let now = $state(Date.now());
	let confirmation = $state.raw<Exclude<Selection, { kind: 'diagnose' }>>();
	const expired = $derived(h?.deadline != null && h.deadline * 1000 <= now);
	const can = $derived.by(() => {
		const values = Object.keys(t.actions) as ChangeKind[];
		return values.filter((kind) => mayChange(status, kind, now));
	});
	const buttons: ChangeKind[] = ['confirm', 'allow', 'cancel', 'renew', 'open_ssh'];
	let operation = supportId();
	let answered = false;
	function note(message: string) {
		trace('vps', message, false, operation);
	}
	function openChoice() {
		if (!check) return;
		operation = supportId();
		choice = new AddressChoice(status.ip, check);
		note('Открыта настройка HTTPS · ' + status.ip + ':' + choice.port);
	}
	function leaveChoice() {
		note('Настройка HTTPS закрыта до отправки');
		choice = undefined;
	}
	$effect(() => {
		if (h?.status !== 'off' || can.includes('publish')) return;
		const reason = uncertain
			? 'результат предыдущей команды неизвестен'
			: !check || !status.review_id
				? 'нет актуальной проверки'
				: !status.ssh_checked
					? 'нет подтверждённого SSH'
					: !check.https_port
						? 'нет свободного порта'
						: !check.addresses_known || !check.addresses.length
							? 'нет адреса для подключения'
							: 'доступные действия · ' + (status.actions?.join(', ') || 'нет');
		trace('vps', 'Включение HTTPS недоступно · ' + reason, false, status.support_id ?? undefined);
	});
	$effect(() => {
		const end = h?.deadline;
		if (end == null) return;
		const timer = setTimeout(
			() => {
				now = Date.now();
				if (confirmation && !answered) note('Подтверждение просрочено · ' + confirmation.kind);
				confirmation = undefined;
			},
			Math.max(0, end * 1000 - Date.now())
		);
		return () => clearTimeout(timer);
	});

	function label(kind: ChangeKind) {
		if (kind === 'cancel' && migration) return 'Вернуть прежний HTTPS';
		if (kind === 'confirm' && !migration) return 'Подтвердить доступ';
		return t.actions[kind];
	}
	function ask(kind: ChangeKind, endpoint: Endpoint | null = savedEndpoint(status)) {
		if (!choice) operation = supportId();
		if (busy || !status.review_id || !mayChange(status, kind)) {
			note(
				'Команда HTTPS не отправлена · ' +
					kind +
					(busy ? ' · выполняется другая операция' : ' · нужна новая проверка')
			);
			return;
		}
		answered = false;
		const review_id = status.review_id;
		if (kind === 'open_ssh') confirmation = { kind, review_id };
		else if (endpoint) confirmation = { kind, review_id, endpoint };
		if (confirmation) note('Запрошено подтверждение · ' + kind + ' · ' + description(confirmation));
		else note('Команда HTTPS не отправлена · ' + kind + ' · нет адреса');
	}
	function description(value: Exclude<Selection, { kind: 'diagnose' }>) {
		if (value.kind === 'open_ssh')
			return (
				'Программа на этом компьютере перезапустится и подключится по SSH. Потребуется снова войти в MyWork. Доступ для коллег не изменится.' +
				(status.remembered ? '' : ' ' + t.nextSsh)
			);
		const { ip, bind, https_port, source } = value.endpoint;
		const access =
			(source === '0.0.0.0/0'
				? 'Разрешить подключения со всех IPv4 '
				: source.endsWith('/32')
					? 'Разрешить подключения с одного адреса '
					: 'Разрешить подключения из всей сети ') +
			source +
			' по TCP на ' +
			bind +
			':' +
			https_port +
			'? ' +
			(ip === bind ? '' : 'Адрес для коллег — ' + ip + ':' + https_port + '. ');
		const warning =
			source === '0.0.0.0/0'
				? 'Доступ со всех IPv4, в том числе из интернета при наличии маршрута. '
				: '';
		switch (value.kind) {
			case 'publish':
				return access + warning + t.publicChanges;
			case 'migrate':
				return (
					access +
					warning +
					'Возможен короткий перерыв. Адрес и приглашение сохранятся. Из-за ограничения сети часть коллег может потерять доступ. Если не подтвердить переход за 5 минут, сервер попытается вернуть прежний HTTPS.'
				);
			case 'renew':
				return (
					'Обновить сертификат для ' +
					ip +
					':' +
					https_port +
					' с прежним центром сертификации? Возможен короткий перерыв.'
				);
			case 'confirm':
				return (
					access +
					warning +
					(migration
						? 'Оставить отдельный nginx и отменить автоматический возврат прежней службы? Адрес и приглашение сохранятся.'
						: 'Сохранить проверенный доступ по HTTPS?')
				);
			case 'allow':
				return (
					'MyWork добавит одно входящее правило в сетевой экран Ubuntu (UFW). ' +
					access +
					warning +
					'Прежние правила не изменятся. Для входа нужна учётная запись MyWork.'
				);
			case 'cancel':
				return (
					(migration
						? 'Попытаться восстановить прежнюю службу HTTPS? Возможен короткий перерыв.'
						: 'Отменить эту настройку HTTPS? Коллеги не смогут подключиться по этому адресу. ') +
					(h?.rule === 'owned'
						? 'Программа удалит своё правило UFW, только если оно не изменилось.'
						: '')
				);
		}
	}
	async function apply() {
		const value = confirmation;
		if (!value) return;
		answered = true;
		if (value.review_id !== status.review_id || !mayChange(status, value.kind) || busy) {
			note(
				'Команда HTTPS не отправлена · ' +
					value.kind +
					(busy ? ' · выполняется другая операция' : ' · подтверждение устарело')
			);
			return;
		}
		note('Действие подтверждено · ' + value.kind);
		await submit(withOperation(value, operation));
	}
</script>

{#if uncertain || expired}
	<Callout tone="warning"
		>Результат изменения не подтверждён. Уточните состояние, прежде чем продолжать.</Callout
	>
{:else}
	{#if !status.ssh_checked && !status.remembered}<p>
			Если потребуется, заново введите данные SSH в разделе «Управление сервером».
		</p>{/if}
	{#if h?.status === 'off' && check}
		<p>MyWork пока не принимает HTTPS{check?.https_port ? ' на порту ' + check.https_port : ''}.</p>
	{:else if h?.local === 'ok' && h.https_port && check}
		<p>
			На сервере проверен HTTPS на порту {h.https_port}.{status.workstation === 'ok'
				? ' Этот компьютер подтвердил мастерскую.'
				: ''}
		</p>
	{/if}
	{#if h?.rollback === 'failed'}<Callout tone="warning"
			>Восстановить прежние настройки полностью не удалось. Попросите администратора проверить
			службу и сетевые правила.</Callout
		>
	{:else if h?.rollback === 'ok'}<p>Сервер сообщил о возврате прежних настроек.</p>{/if}
	{#if h?.deadline}<Callout tone="warning"
			>Подтвердите переход до {new Date(h.deadline * 1000).toLocaleTimeString('ru-RU')} по времени компьютера.
			Затем сервер попытается вернуть прежний HTTPS.</Callout
		>{/if}
	{#if h?.proxy === 'legacy' && !h.backup_ready && status.review_id}<p>
			Перед переходом на отдельный nginx создайте и проверьте копию за последние сутки. Затем
			повторите проверку HTTPS.
		</p>{/if}
	{#if !check && !status.review_id}<p>
			Повторите проверку, чтобы узнать, доступен ли HTTPS сейчас.
		</p>{/if}
	{#if h?.rule === 'owned' && check}<p>Правило MyWork в UFW добавлено. Источник — {h.source}.</p>
	{:else if h?.rule === 'existing'}<p>
			Подходящее правило UFW уже существует. MyWork не изменит его.
		</p>
	{:else if h?.rule === 'changed' || h?.rule === 'conflict' || h?.rule === 'denied'}<p>
			Попросите администратора проверить сетевой экран. MyWork не будет менять правила.
		</p>{/if}
	{#if choice && check}
		<Choices {choice} {busy} ufw={check.ufw} onnote={note} />
		<div class="row">
			<Button disabled={busy} onclick={leaveChoice}
				>{can.includes('migrate') ? ru.common.cancel : t.leaveSsh}</Button
			>
			<Button
				variant="primary"
				disabled={busy || !choice.endpoint}
				onclick={() => ask(can.includes('migrate') ? 'migrate' : 'publish', choice?.endpoint)}
				>{t.httpsReview}</Button
			>
		</div>
	{:else}
		<div class="row">
			{#if check?.https_port && (can.includes('publish') || can.includes('migrate'))}
				<Button disabled={busy} onclick={openChoice}
					>{can.includes('migrate') ? t.actions.migrate : t.selectPort(check.https_port)}</Button
				>
			{/if}
			{#each buttons.filter((kind) => can.includes(kind)) as kind (kind)}
				<Button
					disabled={busy}
					variant={kind === 'confirm' || kind === 'allow' ? 'primary' : 'secondary'}
					onclick={() => ask(kind)}>{label(kind)}</Button
				>
			{/each}
		</div>
	{/if}
{/if}
{#if !Array.isArray(status.actions) || status.actions.includes('diagnose')}
	<div>
		<Button disabled={busy} onclick={() => void submit({ kind: 'diagnose' })}
			>{uncertain || expired ? t.recover : t.again}</Button
		>
	</div>
{/if}
{#if confirmation}
	<ConfirmDialog
		bind:open={
			() => !!confirmation,
			(open) => {
				if (!open && confirmation && !answered)
					note('Подтверждение отменено · ' + confirmation.kind);
				if (!open) confirmation = undefined;
			}
		}
		title={label(confirmation.kind) + '?'}
		description={description(confirmation)}
		confirmLabel={confirmation.kind === 'confirm' && !migration
			? 'Подтвердить доступ'
			: t.confirmActions[confirmation.kind]}
		tone="primary"
		onconfirm={apply}
	/>
{/if}

<style>
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.row:empty {
		display: none;
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
</style>
