// Проверенный комплект для флешки. Файлы в Git не храним. Исполняемый код из архива не запускаем.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, writeFileSync } from 'node:fs';
import { isAbsolute, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const origin = 'https://github.com/Scryptor/MyWork2/releases/download/v3.0.0/';

function download(item) {
	return execFileSync('curl', ['-q', '-fsSL', '--proto', '=https', '--proto-redir', '=https', '--retry', '3',
		'--max-time', '180', '--max-filesize', String(item.size), origin + item.name],
		{ maxBuffer: item.size + 1, timeout: 600_000 });
}

export const kit = {
	version: '0.2.0',
	zip: {
		name: 'MyWorkDiagnostics-0.2.0-win-x64-trial.zip',
		size: 41329608,
		sha256: 'f5bdc8e8d82fa156e04134c58f7933ca6251fc74b1d0957ca8056d0fdf732682'
	},
	guide: {
		name: 'MyWorkDiagnostics-0.2.0-guide.pdf',
		size: 1061876,
		sha256: '70c5ee9c8445ddd55bfd4802fb583117960612045c16cc3a4b46163a3145aa78'
	},
	read: download
};

export function checkedBytes(item, bytes) {
	if (bytes.length !== item.size || createHash('sha256').update(bytes).digest('hex') !== item.sha256)
		throw new Error('Проверьте размер и контрольную сумму файла ' + item.name);
	return bytes;
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
	const path = process.argv[2] ?? join(process.env.RUNNER_TEMP, kit.zip.name);
	if (!isAbsolute(path) || /[\r\n]/.test(path)) throw new Error('Нужен полный путь к архиву диагностики');
	writeFileSync(path, checkedBytes(kit.zip, kit.read(kit.zip)), { flag: 'wx' });
	if (!process.argv[2]) appendFileSync(process.env.GITHUB_ENV, 'MW_DIAGNOSTICS_ZIP=' + path + '\n');
	console.log('Проверен архив MyWork Diagnostics ' + kit.version);
}
