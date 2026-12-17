<script lang="ts">
	import { SvelteMap } from 'svelte/reactivity';
	import Info from '@lucide/svelte/icons/info';
	import { ru } from '#lib/i18n/ru.js';
	import type { Assessment, VpsStatus } from '#lib/platform/vps.js';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import { clean } from '#lib/support/sanitize.js';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	let { result, status }: { result: Assessment; status?: VpsStatus } = $props();
	const t = ru.vps;
	const check = $derived(result.inspection?.version === 1 ? result.inspection : null);
	const https = $derived(status?.https);
	const services = $derived.by(() => {
		const byName = new SvelteMap<string, number[]>();
		for (const service of check?.services ?? []) {
			if (service.port !== 80 && service.port !== 443) continue;
			const name = service.name === 'caddy' ? 'Caddy' : service.name || 'Другая служба';
			byName.set(name, [...(byName.get(name) ?? []), service.port]);
		}
		return [...byName].map(([name, ports]) => name + ' · ' + ports.join(' и ')).join(', ');
	});
	const checkedAt = $derived(result.issue?.checked_at ?? check?.checked_at);
</script>

{#if services && (!status || https?.status === 'off')}<p>
		{services}. MyWork не изменит настройки сайтов.
	</p>{/if}
{#if result.issue?.stage !== 'port' && check?.http_port && (!status || https?.status === 'off')}
	{#if check.https_port === null && check.services_status === 'checked'}<p>
			Нет свободного порта HTTPS. Подключить коллег можно после освобождения порта и новой проверки.
		</p>
	{:else if check.https_port && check.https_port !== 8443 && check.services?.some((service) => service.port === 8443)}<p
		>
			Порт 8443 занят. Для коллег свободен {check.https_port}.
		</p>{/if}
{/if}
<Disclosure title={t.details} icon={Info} inset>
	<div class="facts">
		{#if checkedAt}<p>
				Проверено · {new Date(checkedAt * 1000).toLocaleString('ru-RU')} по времени компьютера
			</p>{/if}
		{#if check}
			{#if check.engine_version}<p>
					Docker Engine {check.engine_version} · Compose {check.compose_version ?? '—'}. Контейнеров
					в работе — {check.running}, остановлено — {check.stopped}.
				</p>{/if}
			{#if check.services_status === 'checked'}
				{#if check.services?.length}<p>
						Занятые порты · {check.services
							.map((s) => s.port + (s.name ? ' (' + s.name + ')' : ''))
							.join(', ')}
					</p>{/if}
			{:else}<p>Занятость портов не проверена.</p>{/if}
			{#if check.http_port}<p>Внутренний HTTP · 127.0.0.1:{check.http_port}</p>{/if}
			{#if !check.addresses_known}<p>Получить местные адреса не удалось.</p>{/if}
			<p>
				UFW · {check.ufw === 'active'
					? 'включён'
					: check.ufw === 'inactive'
						? 'выключен'
						: check.ufw === 'missing'
							? 'не установлен'
							: 'состояние неизвестно'}
			</p>
			<p>
				Ограничение по сети в nginx действует на вход в MyWork. TCP и TLS могут быть доступны и с
				других адресов.
			</p>
		{/if}
		{#if status}
			<p>
				Подключение владельца · {status.route === 'ssh'
					? 'SSH'
					: status.route === 'https'
						? 'HTTPS'
						: 'не определено'}. SSH · {status.ssh_checked ? 'проверен' : 'не проверен'}
			</p>
			{#if https}
				<p>
					HTTPS на сервере · {https.proxy === 'legacy'
						? 'системный nginx'
						: https.proxy === 'container'
							? 'nginx в Docker'
							: 'без прокси'} · {https.local === 'ok'
						? 'проверен'
						: https.local === 'failed'
							? 'ошибка'
							: 'не проверен'}
				</p>
				{#if https.ip}<p>
						Адрес · {https.ip}:{https.https_port}. На сервере · {https.bind ?? '—'}. Откуда разрешён
						вход · {https.source ?? '—'}
					</p>{/if}
				{#if https.rule}<p>
						Правило UFW · {Object.hasOwn(t.rule, https.rule)
							? t.rule[https.rule as keyof typeof t.rule]
							: t.rule.unknown}{https.source ? ' · источник ' + https.source : ''} ({https.rule})
					</p>{/if}
			{/if}
			<p>
				Проверка с компьютера · {status.workstation === 'ok'
					? 'мастерская подтверждена'
					: status.workstation === 'failed'
						? 'ошибка'
						: 'не подтверждена'}
			</p>
		{/if}
		{#each [result.issue, https?.rollback_issue, https?.archive_issue] as issue, index (index)}
			{#if issue}<p>
					{['Причина', 'Откат HTTPS', 'Возврат мастерской'][index]} · {issue.source ===
					'workstation'
						? 'компьютер'
						: 'сервер'} · {clean(
						issue.stage + '/' + issue.code + ' · ' + issue.resource
					)}{issue.expected ? ' · ожидалось ' + clean(issue.expected) : ''}{issue.actual
						? ' · получено ' + clean(issue.actual)
						: ''}
				</p>{/if}
		{/each}
		{#key result.support_id}<div class="row">
				<SupportJournal
					section="vps"
					attempt={result.support_id
						? {
								operation: result.support_id,
								previous: status?.previous_support_id,
								cause: result.issue
							}
						: undefined}
				/>
				{#if status?.previous_support_id}<SupportJournal
						section="vps"
						label={t.previous}
						attempt={{ operation: status.previous_support_id }}
					/>{/if}
			</div>{/key}
	</div>
</Disclosure>

<style>
	.facts,
	.row {
		display: flex;
		gap: var(--space-2);
		min-width: 0;
	}
	.facts {
		flex-direction: column;
		user-select: text;
	}
	.row {
		flex-wrap: wrap;
	}
	p {
		margin: 0;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
</style>
