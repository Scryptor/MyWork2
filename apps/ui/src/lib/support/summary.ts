import type { Attempt, Entry } from './journal.js';
import { ru } from '#lib/i18n/ru.js';

function recoveries(entries: Entry[]) {
	const successes = new Map(entries.filter((e) => e.succeeded && !e.failed).map((e) => [e.id, e]));
	const resolved = new Map<Entry, Entry>();
	for (const e of entries) {
		if (!e.failed || !e.recoveredBy) continue;
		const next = successes.get(e.recoveredBy);
		if (next && next.operation === e.operation && next.section === e.section) resolved.set(e, next);
	}
	return resolved;
}

// Для подтверждённого итога сверяем происхождение и этап. В той же попытке
// бывают пробные отказы, а откат может закончиться своей ошибкой.
export function problemFor(entries: Entry[], hint?: Attempt['cause']) {
	const outcome = entries.findLast((e) => e.httpsResult);
	const cause = outcome?.httpsContext?.cause ?? hint;
	if (outcome && (!outcome.failed || !cause)) return;
	const resolved = recoveries(entries);
	const failed = entries.filter((e) => e.failed && !resolved.has(e));
	if (cause) {
		const key = ' · ' + cause.source + ' · ' + cause.stage + '/' + cause.code + ' · ';
		return failed.findLast((e) => {
			if (e.httpsResult) return false;
			const first = e.message.split('\n', 1)[0]!;
			const index = first.indexOf(key);
			if (index < 0 || /(?:Откат HTTPS|Возврат мастерской)$/.test(first.slice(0, index)))
				return false;
			if (!cause.resource) return true;
			const detail = first.slice(index + key.length);
			return detail === cause.resource || detail.startsWith(cause.resource + ' · ');
		});
	}
	return (
		failed.findLast((e) => /Проверка · (workstation|server) · /.test(e.message)) ??
		failed.find((e) => !e.message.includes('Откат HTTPS · ')) ??
		failed[0]
	);
}

type Stamp = (time: number) => string;

function lastSuccess(entries: Entry[], failure: Entry, stamp: Stamp) {
	const before = entries.slice(0, entries.indexOf(failure));
	// Структурированная причина приходит и после команд отката. Оболочка
	// systemd-run может успешно доставить отчёт об отказе установщика.
	const rollback = before.findLastIndex((e) =>
		/Начат откат (публикации HTTPS|сертификата nginx)/.test(e.message.split('\n', 1)[0]!)
	);
	const step = before.findLast((e, index) => {
		if (e.failed || e.httpsResult || (rollback >= 0 && index >= rollback)) return false;
		const line = e.message.split('\n', 1)[0]!;
		if (/(?:^| · )(?:systemd-run |Откат (?:публикации HTTPS|сертификата nginx))/.test(line))
			return false;
		if (e.succeeded !== undefined) return e.succeeded;
		// Вывод программы может сам содержать, например, текст «HTTP 200».
		if (/(?:^| · )(?:stdout|stderr) · | · VPS \d{4}-\d{2}-\d{2}T/.test(line)) return false;
		// Начало запроса или снимок состояния сами по себе не доказывают успех.
		if (e.section === 'vps')
			return /код выхода 0\b|HTTP [23]\d\d|HTTP 401, ожидался 401|мастерская подтверждена|заверш[её]н|выполнено| · ok · /i.test(
				line
			);
		return !/(?:^| · )Начало$/.test(line);
	});
	return step
		? ['Последний успешный шаг · ' + stamp(step.at) + ' · ' + step.message.split('\n', 1)[0]]
		: [];
}

function describeAttempt(entries: Entry[], stamp: Stamp, hint: Attempt) {
	const lines: string[] = [];
	const outcome = entries.findLast((e) => e.httpsResult);
	const context = outcome?.httpsContext;
	const cause = context?.cause ?? hint.cause;
	if (context) lines.push('Действие · ' + context.action);
	if (!entries.length) lines.push(ru.support.historyLost);
	const problem = problemFor(entries, cause);
	for (const end of new Set(recoveries(entries).values()))
		lines.push('Повторная проверка прошла · ' + end.message);
	// Запрос по SSH мог оборваться до получения ответа. Догруженный
	// результат команды и последующий осмотр сохраняют собственные номера.
	const replies = entries.flatMap((e) => (e.commandResult ? [e.commandResult] : []));
	if (cause?.source === 'workstation' && cause.code === 'retry' && replies.length) {
		lines.push('Сбой на рабочем месте · ' + (problem?.message ?? cause.stage + '/' + cause.code));
		for (const reply of replies) {
			const issue = reply.issue;
			lines.push(
				[
					'Ответ службы VPS',
					reply.action,
					reply.trace,
					reply.ok ? 'выполнено' : reply.error || 'отказ',
					issue?.source,
					issue && issue.stage + '/' + issue.code,
					issue?.resource,
					issue?.expected && 'ожидалось ' + issue.expected,
					issue?.actual && 'получено ' + issue.actual
				]
					.filter(Boolean)
					.join(' · ')
			);
		}
	} else if (problem) {
		lines.push('Первичная причина · ' + stamp(problem.at) + ' · ' + problem.message);
		lines.push(...lastSuccess(entries, problem, stamp));
	} else if (cause && outcome?.failed !== false) {
		lines.push(
			'Первичная причина · ' +
				cause.source +
				' · ' +
				cause.stage +
				'/' +
				cause.code +
				(cause.resource ? ' · ' + cause.resource : '') +
				(cause.expected ? ' · ожидалось ' + cause.expected : '') +
				(cause.actual ? ' · получено ' + cause.actual : '') +
				' · Подробная запись недоступна.'
		);
	} else if (outcome?.failed) lines.push('Причина отказа не подтверждена.');
	// Публикация начинается с осмотра. Его пропуск теряет силу после
	// следующего запроса с рабочего места в рамках этой же операции.
	const lastCheck = entries.findLast((e) =>
		/HTTPS с рабочего места (не проверялся|· )|Проверка · workstation · (tcp|tls|http|identity)\//.test(
			e.message.split('\n', 1)[0]!
		)
	);
	if (
		lastCheck?.message.includes('HTTPS с рабочего места не проверялся') &&
		!outcome?.message.match(/HTTPS с рабочего места (?:ok|failed)\b/)
	)
		lines.push(lastCheck.message);
	else if (
		outcome?.message.includes('публикация off') &&
		outcome.message.includes('с рабочего места unchecked')
	)
		lines.push('HTTPS с рабочего места не проверялся · публикация выключена');
	const rollback = entries.findLast(
		(e) =>
			e.message.includes('Откат HTTPS · ') ||
			e.message.includes('Откат публикации HTTPS завершён') ||
			e.message.includes('Откат сертификата nginx завершён')
	);
	if (rollback && rollback !== problem) lines.push(rollback.message);
	const end = entries.at(-1);
	if (outcome) lines.push('Итог проверки HTTPS · ' + outcome.message);
	else if (end && end !== problem && (!cause || end.failed))
		lines.push('Последняя запись попытки · ' + end.message);
	return {
		lines,
		previous:
			context?.previous ??
			entries.findLast((e) => e.previousOperation)?.previousOperation ??
			hint.previous
	};
}

// Для закреплённой в карточке попытки ищем причины и итоги во всей доступной
// истории. Фильтры определяют список событий под заголовком отчёта.
export function summary(
	selected: Entry[],
	stamp: Stamp,
	attempt?: Attempt,
	single = false,
	choice?: Entry,
	all: Entry[] = selected
) {
	const grouped = new Map<string, Entry[]>();
	const outcomes = new Map<string, Entry>();
	const links = new Map<string, string>();
	for (const entry of attempt ? all : selected) {
		const group = grouped.get(entry.operation);
		if (group) group.push(entry);
		else grouped.set(entry.operation, [entry]);
		if (entry.httpsResult) outcomes.set(entry.operation, entry);
		const previous = entry.httpsContext?.previous ?? entry.previousOperation;
		if (previous) links.set(entry.operation, previous);
	}
	const lines: string[] = [];
	// В общей истории новая проверка может быть успешной и не иметь
	// отношения к последнему сбою. Не связываем независимые операции.
	const lastHttps = !attempt && !single ? selected.findLast((e) => e.httpsResult) : undefined;
	function separateResult() {
		if (lastHttps)
			lines.push('Последняя проверка HTTPS · ' + lastHttps.operation + ' · ' + lastHttps.message);
	}
	let focus = attempt;
	if (!focus) {
		const resolved = recoveries(selected);
		const problem = single
			? choice
			: selected.findLast(
					(e) => e.failed && !resolved.has(e) && outcomes.get(e.operation)?.failed !== false
				);
		if (problem) {
			lines.push(
				'Последняя проблема · ' +
					stamp(problem.at) +
					' · операция ' +
					problem.operation +
					' · ' +
					problem.message
			);
			if (problem.section !== 'vps') {
				lines.push(...lastSuccess(grouped.get(problem.operation) ?? [], problem, stamp));
				separateResult();
				return lines;
			}
			let operation = problem.operation;
			if (!single) {
				// Последняя перепроверка может быть успешной. Следуем только по
				// явным ссылкам на выбранную проблему, даже после перезапуска.
				const related = new Set([operation]);
				for (const [id, previous] of links) {
					if (related.has(previous) && !related.has(id)) {
						operation = id;
						related.add(operation);
					}
				}
			}
			focus = { operation };
		} else {
			const last = selected.findLast((e) => e.httpsResult || resolved.has(e));
			if (last) focus = { operation: last.operation };
		}
	}
	const visited = new Set<string>();
	while (focus && !visited.has(focus.operation)) {
		lines.push((visited.size ? 'Предыдущая попытка · ' : 'Попытка · ') + focus.operation);
		visited.add(focus.operation);
		const result = describeAttempt(grouped.get(focus.operation) ?? [], stamp, focus);
		lines.push(...result.lines);
		if (single) {
			if (result.previous) lines.push('Предыдущая попытка · ' + result.previous);
			break;
		}
		focus = result.previous ? { operation: result.previous } : undefined;
	}
	if (lastHttps && !visited.has(lastHttps.operation)) separateResult();
	return lines;
}
