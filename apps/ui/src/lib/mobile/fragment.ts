export function discardCode(): void {
	window.history.replaceState(
		window.history.state,
		'',
		window.location.pathname + window.location.search
	);
}

/** Читаем одноразовый секрет только на странице обмена. При перезагрузке приглашение уже скрыто. */
export function takeCode(): string | null {
	const code = window.location.hash.slice(1);
	if (!code) return null;
	discardCode();
	return /^[a-f0-9]{64}$/.test(code) ? code : null;
}
