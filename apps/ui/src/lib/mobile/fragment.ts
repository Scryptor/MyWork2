/** Читаем одноразовый секрет только на странице обмена. При перезагрузке приглашение уже скрыто. */
export function takeCode(): string | null {
	const code = window.location.hash.slice(1);
	if (!code) return null;
	window.history.replaceState(
		window.history.state,
		'',
		window.location.pathname + window.location.search
	);
	return /^[a-f0-9]{64}$/.test(code) ? code : null;
}
