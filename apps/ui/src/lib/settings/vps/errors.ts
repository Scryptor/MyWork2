import type { VpsIssue, Assessment } from '#lib/platform/vps.js';
import { formatBytes } from '#lib/format/bytes.js';
import { ru } from '#lib/i18n/ru.js';

// Текст исключения может содержать путь или сообщение из SSH. Показываем только известные коды.
export function errorCode(error: unknown): keyof typeof ru.vps.errors {
	const code = error instanceof Error ? error.message : error;
	return typeof code === 'string' && Object.hasOwn(ru.vps.errors, code)
		? (code as keyof typeof ru.vps.errors)
		: 'unknown';
}

export function vpsError(error: unknown) {
	return ru.vps.errors[errorCode(error)];
}

const causes = new Map([
	[
		'docker/stopped',
		'Docker остановлен или не готов. MyWork не будет включать его. Повторите проверку, когда администратор разрешит запуск службы.'
	],
	[
		'docker/unknown',
		'Не удалось определить состояние Docker. Попросите администратора проверить службу и доступ к ней.'
	],
	['docker/denied', 'Нет прав на проверку Docker. Уточните права пользователя у администратора.'],
	['docker/missing', 'Docker не найден. Попросите администратора проверить установку Docker.'],
	['docker/changed', 'Пакеты Docker изменились. Проверьте их с администратором.'],
	['docker/foreign', 'Найдена другая конфигурация Docker. Настройте Docker вручную.'],
	['port/unavailable', 'Нет свободного порта HTTPS. После освобождения порта повторите проверку.'],
	[
		'proxy_image/pull',
		'Не удалось загрузить образ nginx. Проверьте связь сервера с реестром образов.'
	],
	[
		'proxy_image/platform',
		'Образ nginx не прошёл проверку для linux/amd64. Обратитесь к администратору.'
	],
	[
		'certificate/authority',
		'Не удалось подтвердить центр сертификации мастерской. Сверьте его с владельцем. Доверие не изменено.'
	],
	['certificate/csr', 'Не удалось создать запрос на сертификат. Проверьте доступ к OpenSSL.'],
	[
		'certificate/signature',
		'Не удалось подписать или проверить сертификат. Проверьте ключ и центр сертификации.'
	],
	['certificate/ip', 'Сертификат выпущен для другого IP. Сверьте адрес с администратором.'],
	[
		'certificate/expired',
		'Истёк срок действия сертификата. Обновите сертификат HTTPS через проверенное подключение SSH.'
	],
	['proxy/start', 'Не удалось запустить HTTPS для MyWork. Проверьте порт и состояние Docker.'],
	['proxy/create', 'Не удалось создать контейнер nginx. Проверьте Docker и место на диске.'],
	['proxy/trial', 'Пробный запуск HTTPS на закрытом порту не прошёл проверку.'],
	['proxy/reload', 'Не удалось применить настройки системного nginx. Проверьте его состояние.'],
	['proxy/stopped', 'Служба HTTPS MyWork остановлена. Уточните причину у администратора.'],
	['proxy/interrupted', 'Переход прерван. Уточните состояние HTTPS.'],
	['https_local/verify', 'Не удалось проверить HTTPS на сервере. Проверьте службу MyWork.'],
	['https_local/leaf', 'Сервер предъявил другой сертификат. Сверьте сертификат с администратором.'],
	[
		'https_local/identity',
		'Ответ на сервере не совпадает с данными мастерской. Сверьте адрес с владельцем.'
	],
	[
		'approval/changed',
		'Условия на сервере изменились. Проверьте доступ снова перед подтверждением.'
	],
	[
		'approval/expired',
		'Время для подтверждения перехода истекло. Уточните состояние прежнего адреса.'
	],
	[
		'backup/required',
		'Для перехода нужна проверенная копия за последние сутки. Создайте копию и проверьте восстановление.'
	],
	[
		'rollback/timer',
		'Не удалось подготовить автоматический возврат прежнего адреса. Проверьте systemd.'
	],
	['rollback/failed', 'Не удалось вернуть прежние настройки. Требуется проверка администратора.'],
	['ufw/changed', 'Правило UFW изменилось. Проверьте его с администратором.'],
	['ufw/rule', 'Изменение правила UFW не подтверждено. Попросите администратора проверить правила.']
]);

function bytes(value: string | null) {
	return value && /^\d+$/.test(value) ? formatBytes(Number(value)) : 'неизвестно';
}

export function issueText(issue: VpsIssue, fallback?: string | null, hadAddress = false): string {
	const { stage, code, resource, actual, expected } = issue;
	const got = actual ?? '—';
	if (stage === 'ownership')
		return (
			'Не удалось подтвердить принадлежность ресурса MyWork — ' +
			resource +
			'. Проверьте его с администратором.'
		);
	if (stage === 'disk')
		return (
			'Недостаточно места в ' +
			resource +
			'. Свободно ' +
			bytes(actual) +
			', нужно ' +
			bytes(expected) +
			'. Увеличьте доступное место и повторите проверку.'
		);
	if (stage === 'docker' && code === 'incompatible')
		return (
			'Установлен ' +
			(resource === 'compose'
				? 'Docker Compose ' + got + ', требуется 2+.'
				: 'Docker Engine ' + got + ', требуется 28+.') +
			' Обсудите обновление с администратором.'
		);
	if (stage === 'docker' && code === 'package_conflict')
		return (
			'Конфликт пакетов Docker — ' +
			resource +
			'. Уточните у администратора, как установить Docker вручную.'
		);
	if (stage === 'port') {
		if (resource === 'http')
			return (
				'Нет свободного порта для внутреннего HTTP MyWork' +
				(expected ? ' (' + expected + ')' : '') +
				'. Освободите порт и повторите проверку.'
			);
		if (code === 'occupied')
			return (
				'Порт ' +
				(expected ?? 'HTTPS') +
				' уже занят. ' +
				(actual
					? 'Свободен ' +
						got +
						'.' +
						(hadAddress ? ' При смене адреса выдайте новые приглашения.' : '')
					: 'Проверьте занятые порты.')
			);
	}
	if (stage === 'tcp') {
		const message =
			code === 'timeout'
				? 'истекло время ожидания'
				: code === 'refused'
					? 'соединение отклонено'
					: 'нет связи';
		return (
			'С этого компьютера не удалось подключиться к ' +
			resource +
			' — ' +
			message +
			'. Проверка сертификата ещё не началась. Проверьте сеть и входящие подключения.'
		);
	}
	if (stage === 'tls') {
		const prefix = 'Соединение с ' + resource + ' установлено, но ';
		if (code === 'timeout') return prefix + 'истекло время проверки сертификата.';
		if (code === 'expired') return prefix + 'сертификат не действует на дату этого компьютера.';
		if (code === 'interrupted')
			return prefix + 'связь прервалась при проверке сертификата. Повторите проверку.';
		return prefix + 'не удалось проверить сертификат TLS. Сверьте адрес и центр сертификации.';
	}
	if (stage === 'http' || (stage === 'https_local' && code === 'http'))
		return (
			(stage === 'http' ? 'С этого компьютера' : 'На сервере') +
			' HTTPS для ' +
			resource +
			' не прошёл проверку. ' +
			(code === 'timeout'
				? 'Время ожидания HTTP истекло.'
				: actual
					? 'Получен HTTP ' + got + '. Проверьте ответ MyWork.'
					: 'Не удалось получить ответ HTTP.')
		);
	if (stage === 'identity')
		return (
			'Адрес ' +
			resource +
			' ответил, но данные мастерской не совпадают. Проверьте адрес с владельцем. Приглашение недоступно.'
		);
	if (stage === 'https_local')
		return (
			causes.get(stage + '/' + code) ??
			'Не удалось проверить HTTPS на сервере. Проверьте службу MyWork.'
		);
	return causes.get(stage + '/' + code) ?? vpsError(fallback ?? code);
}

export function stagingInspectionFailed({ issue, problem }: Assessment) {
	return (
		problem === 'occupied' &&
		issue?.source === 'server' &&
		issue.stage === 'inspect' &&
		issue.code === 'conflict' &&
		issue.resource === 'staging'
	);
}

export function problemText(result: Assessment, hadAddress = false, staging = false) {
	if (staging && stagingInspectionFailed(result))
		return 'Не удалось завершить проверку сервера. Повторите проверку по SSH.';
	const issue = result.issue;
	if (staging && issue?.stage === 'port' && issue.code === 'occupied' && issue.expected)
		return (
			'Для продолжения нужен прежний порт. Освободите порт ' +
			issue.expected +
			' и повторите проверку.'
		);
	if (result.issue) return issueText(result.issue, result.problem, hadAddress);
	return result.problem ? vpsError(result.problem) : '';
}
