import type { LabelJob } from '$api/LabelJob';

export const active = (j: LabelJob) => ['reserved', 'queued', 'sending'].includes(j.status);
export function stage(j: LabelJob) {
	const states: Record<string, string> = {
		queued: 'В очереди',
		reserved: 'Подготовка',
		sending: 'Передача',
		blocked: 'Ожидает продолжения',
		complete: 'Печать подтверждена',
		spooled: 'Передано в очередь печати',
		unknown: j.reason || 'Результат неизвестен. Проверьте ленту',
		cancelled: 'Снято с печати'
	};
	return states[j.status] ?? 'Проверьте историю печати';
}

export function jobActions(job: LabelJob) {
	const blocked = job.status === 'blocked';
	return {
		resume: job.mine && blocked,
		cancel: blocked || (job.mine && ['queued', 'reserved'].includes(job.status)),
		repeat: job.mine && !blocked && !active(job)
	};
}
