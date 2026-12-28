import { vi } from 'vitest';
import type { MasterRateHistory } from '$api/MasterRateHistory';

/** Меняем только часы и интервал проверки ставок. События интерфейса обрабатываются как обычно. */
export function clockAt(instant?: string) {
	vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
	if (instant) vi.setSystemTime(new Date(instant));
}

export function schedule(
	now: string,
	start: string,
	percent: number,
	personal = false
): MasterRateHistory {
	const active = now >= start;
	return {
		master_user_id: personal ? 12 : null,
		version: 3,
		now,
		initial_percent: 50,
		general_percent: active && !personal ? percent : 50,
		current_percent: active ? percent : 50,
		effective_at: active ? start : null,
		rates: [{ effective_at: start, percent }]
	};
}
