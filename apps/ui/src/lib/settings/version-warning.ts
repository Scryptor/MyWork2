/** Номера из product_version(), включая старые выпуски вида 0.0.8.6. */
function parseVersion(version: string) {
	const match = /^(\d+\.\d+\.\d+)(?:\.(\d+)|-([a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*))?$/.exec(version);
	if (!match) return null;
	const release = [...match[1]!.split('.'), match[2] ?? '0'];
	const prerelease = match[3]?.split('.') ?? [];
	if ([...release, ...prerelease].some((part) => /^0\d+$/.test(part))) return null;
	return { release, prerelease };
}

/** В предрелизе числовые части идут перед текстовыми, текстовые сравниваются по ASCII. */
function compareParts(a: string[], b: string[]): number {
	for (let i = 0; i < Math.min(a.length, b.length); i++) {
		const left = a[i]!;
		const right = b[i]!;
		if (left === right) continue;
		const numericLeft = /^\d+$/.test(left);
		const numericRight = /^\d+$/.test(right);
		if (numericLeft !== numericRight) return numericLeft ? -1 : 1;
		if (numericLeft && left.length !== right.length) return left.length - right.length;
		return left < right ? -1 : 1;
	}
	return a.length - b.length;
}

export function outdatedSide(client: string, server: string): 'client' | 'server' | null {
	const local = parseVersion(client);
	const remote = parseVersion(server);
	if (!local || !remote) return null;
	let order = compareParts(local.release, remote.release);
	if (!order) {
		if (!local.prerelease.length && remote.prerelease.length) return 'server';
		if (!remote.prerelease.length && local.prerelease.length) return 'client';
		order = compareParts(local.prerelease, remote.prerelease);
	}
	return order < 0 ? 'client' : order > 0 ? 'server' : null;
}
