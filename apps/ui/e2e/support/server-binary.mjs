import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const repoRoot = fileURLToPath(new URL('../../../../', import.meta.url));

export function serverBinary() {
	if (process.env.MW_E2E_SERVER_BIN) return path.resolve(process.env.MW_E2E_SERVER_BIN);
	const target = process.env.CARGO_TARGET_DIR
		? path.resolve(process.env.CARGO_TARGET_DIR)
		: path.join(repoRoot, 'target');
	return path.join(target, 'debug', process.platform === 'win32' ? 'mw-server.exe' : 'mw-server');
}

// Даже при запуске из окружения рабочего сервера тестам нужна своя временная SQLite.
export function serverEnvironment() {
	const env = { ...process.env };
	delete env.MW_DATABASE_URL;
	delete env.MW_DATA_DIR;
	return env;
}

/** @param {string} dataDir */
export const dataArgs = (dataDir) => ['--data-dir', dataDir, '--timezone', 'UTC'];

/**
 * @param {number} port
 * @param {string} dataDir
 * @param {boolean} [fresh]
 */
export const serveArgs = (port, dataDir, fresh = false) => [
	'--listen',
	`127.0.0.1:${port}`,
	...dataArgs(dataDir),
	'--ui-dir',
	path.join(repoRoot, 'apps/ui/build'),
	'--exit-on-stdin-close',
	...(fresh ? [] : ['--assume-setup']),
	'serve'
];
