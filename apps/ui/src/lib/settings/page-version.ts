import { settleQueues } from '#lib/app/session-reset.js';

/** Перезагрузка возможна только по команде пользователя после сохранения правок. */
export async function reloadForUpdate(reload = () => location.reload()): Promise<boolean> {
	if (!(await settleQueues())) return false;
	reload();
	return true;
}
