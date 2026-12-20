// Сверка версий до получения заметок, подписи или упаковки. В задании notes ещё нет npm-пакетов.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

function manifestVersion(text, section) {
	let current;
	for (const line of text.split(/\r?\n/)) {
		const entry = line.split('#', 1)[0].trim();
		if (entry.startsWith('[')) current = entry;
		if (current === section && /^version\s*=/.test(entry)) {
			return entry.match(/^version\s*=\s*["']([^"']+)["']$/)?.[1];
		}
	}
}

export function versionProblems(root) {
	const read = file => readFileSync(join(root, file), 'utf8');
	const expected = manifestVersion(read('Cargo.toml'), '[workspace.package]');
	if (!expected) return ['Cargo.toml: не указана версия в [workspace.package]'];
	const problems = [];
	function check(file, actual) {
		if (actual !== expected) problems.push(file + ': ' + (actual ?? 'нет версии') + ', ожидалось ' + expected);
	}

	const desktop = 'apps/desktop/src-tauri/';
	check(desktop + 'Cargo.toml', manifestVersion(read(desktop + 'Cargo.toml'), '[package]'));
	check(desktop + 'tauri.conf.json', JSON.parse(read(desktop + 'tauri.conf.json')).version);
	for (const dir of ['apps/ui/', 'apps/desktop/']) {
		check(dir + 'package.json', JSON.parse(read(dir + 'package.json')).version);
		const file = dir + 'package-lock.json';
		const lock = JSON.parse(read(file));
		check(file, lock.version);
		check(file + ' (корневой пакет)', lock.packages?.['']?.version);
	}
	for (const file of ['Cargo.lock', desktop + 'Cargo.lock']) {
		for (const pkg of read(file).split(/^\[\[package\]\]\s*$/m)) {
			const name = pkg.match(/^name = "(mw-[^"]+)"$/m)?.[1];
			if (name) check(file + ' (' + name + ')', pkg.match(/^version = "([^"]+)"$/m)?.[1]);
		}
	}
	for (const name of ['README', 'RUST', 'NPM', 'NOTICES']) {
		const file = 'apps/ui/static/licenses/' + name + '.txt';
		check(file, read(file).split(/\r?\n/, 1)[0].match(/MyWork\s+(\S+)/)?.[1]);
	}
	const notes = 'docs/releases/' + expected + '.md';
	if (!existsSync(join(root, notes))) problems.push(notes + ': нет заметок выпуска');
	return problems;
}
