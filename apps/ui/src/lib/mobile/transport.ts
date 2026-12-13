/** Адрес интерфейса хоста, на котором допустим HTTP в сети мастерской. */
export function privateIPv4(hostname: string): boolean {
	const parts = hostname.split('.');
	if (
		parts.length !== 4 ||
		parts.some((part) => !/^(0|[1-9]\d{0,2})$/.test(part) || Number(part) > 255)
	)
		return false;
	const [a, b] = parts.map(Number);
	return a === 10 || (a === 172 && b! >= 16 && b! <= 31) || (a === 192 && b === 168);
}

/** Встроенное окно работает через loopback. Его запросы по HTTP не выходят в сеть. */
export function plainNetwork(
	{ protocol, hostname }: Pick<Location, 'protocol' | 'hostname'> = window.location
): boolean {
	return protocol === 'http:' && !/^(localhost\.?|127\.\d+\.\d+\.\d+|\[::1\])$/i.test(hostname);
}
