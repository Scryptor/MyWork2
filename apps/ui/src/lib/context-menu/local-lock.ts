/** Без Web Locks (в том числе по HTTP в локальной сети) вкладки могут
 * синхронизировать запись через эксклюзивную транзакцию IndexedDB.
 * В базе нет данных меню. Сам профиль остаётся в localStorage. */
export async function withMenuLock(key: string, write: () => void): Promise<void> {
	if (navigator.locks) return navigator.locks.request(key, write);
	const unavailable = new Error(
		'Браузер не поддерживает безопасное сохранение меню между вкладками. Экспортируйте черновик.'
	);
	if (!globalThis.indexedDB) throw unavailable;
	await new Promise<void>((resolve, reject) => {
		const open = indexedDB.open('mw.contextMenus.locks', 1);
		open.onupgradeneeded = () => open.result.createObjectStore('writers');
		open.onerror = () => reject(unavailable);
		open.onsuccess = () => {
			const db = open.result;
			try {
				const tx = db.transaction('writers', 'readwrite');
				tx.onabort = () => reject(unavailable);
				tx.oncomplete = () => resolve();
				// Первый запрос выполняется только после завершения предыдущего писателя.
				tx.objectStore('writers').get(key).onsuccess = () => {
					try {
						write();
					} catch (error) {
						reject(error);
					}
				};
			} catch {
				reject(unavailable);
			} finally {
				// Открытая транзакция завершается до закрытия соединения.
				db.close();
			}
		};
	});
}
