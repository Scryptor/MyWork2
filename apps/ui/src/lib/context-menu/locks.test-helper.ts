import { beforeEach } from 'vitest';

/** В jsdom нет ни Web Locks, ни IndexedDB. Конкуренцию вкладок проверяет браузер. */
export function useMenuLocks() {
	beforeEach(() => {
		if (navigator.locks) return;
		const target = navigator;
		Object.defineProperty(target, 'locks', {
			configurable: true,
			value: { request: async (_key: string, write: () => void) => write() }
		});
		return () => {
			Reflect.deleteProperty(target, 'locks');
		};
	});
}
