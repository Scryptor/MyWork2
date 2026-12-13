// Проверки без публикации. Ключ Tauri одноразовый, существует только во временной папке.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { after, afterEach, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { checkNotesFile, prepareDraft, releaseConfig, saveNotes, stagePackages } from './update-release.mjs';

const version = '0.1.1-beta.1';
const tag = 'v' + version;
const body = '## Печать\r\n\r\n- **Готово** — и в сети.\r\n';
const notesHash = createHash('sha256').update(body).digest('hex');
const draft = { id: 8, draft: true, tag_name: tag, prerelease: true, body, assets: [] };
const files = [
	['linux-x64', '04-MyWork_0.1.1-beta.1_amd64.AppImage', 'appimage', '94'],
	['windows-x64', '01-MyWork_0.1.1-beta.1_x64-setup.exe', 'nsis', '91'],
	['macos-universal', '90-MyWork.app.tar.gz', 'macos', '92'],
	['linux-x64', '03-MyWork_0.1.1-beta.1_amd64.deb', 'deb', '93'],
	['macos-universal', '02-MyWork_0.1.1-beta.1_universal.dmg', 'dmg']
];
const tauri = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url));
const dir = mkdtempSync(join(tmpdir(), 'mywork-update-'));
const root = join(dir, 'assets');
const bundle = join(dir, 'bundle');
const paths = files.map(([platform, name]) => join(root, 'mywork-' + platform, name));
const source = { version, tag, sha: 'a'.repeat(40), repository: 'Scryptor/MyWork2', ref: 'refs/heads/main' };
let publicKey, signingEnv;

after(() => rmSync(dir, { recursive: true, force: true }));
afterEach(() => rmSync(join(root, 'latest.json'), { force: true }));
before(async () => {
	const key = join(dir, 'test.key');
	const password = randomBytes(16).toString('hex');
	const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password };
	delete env.TAURI_SIGNING_PRIVATE_KEY;
	delete env.TAURI_SIGNING_PRIVATE_KEY_PATH;
	const signer = (...args) => execFileSync(process.execPath, [tauri, 'signer', ...args], {
		cwd: dir, stdio: 'ignore', env
	});
	signer('generate', '--ci', '--password', password, '--write-keys', key);
	publicKey = readFileSync(key + '.pub', 'utf8');
	signingEnv = { ...env, TAURI_SIGNING_PRIVATE_KEY: readFileSync(key, 'utf8') };
	mkdirSync(root);
	for (const [platform, name, folder, signature] of files) {
		mkdirSync(join(bundle, folder), { recursive: true });
		const file = join(bundle, folder, name.slice(3));
		writeFileSync(file, 'Синтетическая сборка ' + platform);
		if (signature) signer('sign', '--app-version', version, '--private-key-path', key, file);
	}
	for (const platform of new Set(files.map(([platform]) => platform))) {
		await stagePackages({
			bundle, output: join(root, 'mywork-' + platform), platform, version, publicKey, env: signingEnv
		});
	}
});

const config = (changes = {}) => releaseConfig({ ...source, publicKey, tagSha: source.sha, ...changes });
function prepare(release = draft, upload = () => {}) {
	const assets = [...release.assets];
	return prepareDraft({
		root, version, publicKey, notesHash, readDraft: () => ({ ...release, assets }),
		upload(id, path, asset) {
			upload(id, path, asset);
			assets.push({ ...asset, size: readFileSync(path).length });
		}
	});
}

test('заметки сохраняются в отдельный UTF-8 файл с исходными переводами строк', () => {
	const path = join(dir, 'release-notes.md');
	assert.equal(saveNotes(draft, version, path), notesHash);
	assert.deepEqual(readFileSync(path), Buffer.from(body));
	checkNotesFile(path, notesHash);
	writeFileSync(path, body.replaceAll('\r\n', '\n'));
	assert.throws(() => checkNotesFile(path, notesHash), /заметок/);
	for (const bad of ['\ufeff' + body, body + '\0', body + '\ud800']) {
		assert.throws(() => saveNotes({ ...draft, body: bad }, version, path + '.invalid'), /UTF-8/);
	}
});

test('изменение заметок после сборки блокирует загрузку до первого файла', async () => {
	let sent = 0;
	await assert.rejects(prepare({ ...draft, body: body + '\n' }, () => { sent++; }), /заметок/);
	assert.equal(sent, 0);
});

test('подпись разрешена только для доверенного коммита с совпадающими SemVer и ключом', () => {
	assert.equal(config().bundle.createUpdaterArtifacts, true);
	assert.equal(config().plugins.updater.pubkey, publicKey);
	assert.doesNotThrow(() => config({ version: '0.1.0', tag: 'v0.1.0' }));
	for (const change of [
		{ tag: 'v0.1.0' }, { tagSha: 'b'.repeat(40) }, { repository: 'other/MyWork2' },
		{ ref: 'refs/heads/another' }, { publicKey: '' }, { publicKey: 'not-a-key' }
	]) assert.throws(() => config(change));
	for (const invalid of ['0.0.8+6', '01.2.3', '1.2.3-beta.01', '1.2.3/-', '1.2.3-']) {
		assert.throws(() => config({ version: invalid, tag: 'v' + invalid }));
	}
});

test('нумерует копии пакетов до подписи и сохраняет без изменений байты сборки', () => {
	for (const [i, path] of paths.entries()) {
		const [, name, folder, signature] = files[i];
		assert.deepEqual(readFileSync(path), readFileSync(join(bundle, folder, name.slice(3))));
		if (!signature) continue;
		const signed = Buffer.from(readFileSync(path + '.sig', 'utf8'), 'base64').toString();
		assert.ok(signed.includes('\tfile:' + name + '\tversion:' + version));
	}
});

test('не подписывает повторно пакет, изменённый после tauri bundle', async () => {
	const [platform, name, folder] = files[1];
	const source = join(bundle, folder, name.slice(3));
	const original = readFileSync(source);
	try {
		writeFileSync(source, 'Подмена');
		await assert.rejects(stagePackages({
			bundle, output: join(dir, 'modified'), platform, version, publicKey, env: signingEnv
		}), /Подпись не подходит/);
	} finally {
		writeFileSync(source, original);
	}
});

test('загружает пронумерованные файлы с русскими названиями и завершает черновик манифестом', async () => {
	const sent = [];
	let manifest;
	await prepare(draft, (id, path, { name, label }) => {
		assert.equal(id, draft.id);
		sent.push(name);
		if (name === 'latest.json') {
			assert.equal(label, 'Служебный файл обновлений MyWork (latest.json)');
			manifest = JSON.parse(readFileSync(path, 'utf8'));
		} else {
			assert.ok(label.startsWith(name.slice(0, 2) + ' · '));
			assert.match(label, /[А-Яа-яЁё]/u);
			assert.equal(basename(path).slice(3), name.slice(3));
		}
	});
	assert.equal(sent.at(-1), 'latest.json');
	assert.deepEqual(sent.slice(0, -1), [
		...paths.map(path => basename(path)),
		...files.flatMap(([, name, , signature]) => signature ? [signature + name.slice(2) + '.sig'] : [])
	].sort());
	assert.equal(manifest.notes, body);
	assert.equal(manifest.version, version);
	assert.ok(Date.parse(manifest.pub_date));
	assert.deepEqual(Object.keys(manifest.platforms).sort(), [
		'darwin-aarch64', 'darwin-x86_64', 'linux-x86_64', 'windows-x86_64'
	]);
	for (const [i, platform] of ['linux-x86_64', 'windows-x86_64', 'darwin-x86_64', 'darwin-aarch64'].entries()) {
		const file = paths[Math.min(i, 2)];
		assert.deepEqual(manifest.platforms[platform], {
			url: 'https://github.com/Scryptor/MyWork2/releases/download/' + tag + '/' + basename(file),
			size: readFileSync(file).length,
			signature: readFileSync(file + '.sig', 'utf8')
		});
	}
});

test('пропуск нумерации, неверный номер и отсутствие подписи DEB исключают загрузку', async () => {
	let sent = 0;
	const file = paths[4];
	for (const prefix of ['', '03-']) {
		const other = join(root, 'mywork-macos-universal', prefix + basename(file).slice(3));
		renameSync(file, other);
		try { await assert.rejects(prepare(draft, () => { sent++; })); }
		finally { renameSync(other, file); }
	}
	const signature = paths[3] + '.sig';
	renameSync(signature, join(dir, 'backup.sig'));
	try { await assert.rejects(prepare(draft, () => { sent++; })); }
	finally { renameSync(join(dir, 'backup.sig'), signature); }
	assert.equal(sent, 0);
});

test('не пишет в опубликованный, непустой, чужой или неверно помеченный выпуск', async () => {
	for (const change of [
		{ draft: false }, { assets: [{ name: 'exists' }] }, { tag_name: 'v0.1.0' }, { prerelease: false },
		{ body: 'English' }, { body: 'я'.repeat(131073) }
	]) await assert.rejects(prepare({ ...draft, ...change }));
});

test('если выпуск изменился в процессе, останавливается до отправки манифеста', async () => {
	let sent = 0;
	await assert.rejects(prepareDraft({
		root, version, publicKey, notesHash,
		readDraft: () => sent ? { ...draft, body: 'Другой текст' } : draft,
		upload: () => { sent++; }
	}));
	assert.equal(sent, 1);
});

test('подпись из другого выпуска или от другого ключа не подходит', async () => {
	const other = '0.1.2-beta.1';
	await assert.rejects(prepareDraft({
		root, version: other, publicKey, notesHash, readDraft: () => ({ ...draft, tag_name: 'v' + other })
	}), /версии/);
	const lines = Buffer.from(publicKey, 'base64').toString().split('\n');
	const bytes = Buffer.from(lines[1], 'base64');
	bytes[10] ^= 1;
	lines[1] = bytes.toString('base64');
	await assert.rejects(prepareDraft({
		root, version, notesHash, publicKey: Buffer.from(lines.join('\n')).toString('base64'), readDraft: () => draft
	}), /подписи/);
});

test('нет подписи, подмена пакета, подписи или версии останавливают загрузку', async () => {
	const file = paths[0];
	const signature = readFileSync(file + '.sig', 'utf8');
	const original = readFileSync(file);
	const text = Buffer.from(signature, 'base64').toString('utf8');
	assert.ok(text.includes('\tversion:' + version));
	try {
		rmSync(file + '.sig');
		await assert.rejects(prepare());
		for (const bad of [text.replace('version:' + version, 'version:0.1.2'), text.replace('timestamp:', 'bad:'), '']) {
			writeFileSync(file + '.sig', Buffer.from(bad).toString('base64'));
			await assert.rejects(prepare());
		}
		writeFileSync(file + '.sig', signature);
		writeFileSync(file, 'Подмена');
		await assert.rejects(prepare());
	} finally {
		writeFileSync(file, original);
		writeFileSync(file + '.sig', signature);
	}
});

test('посторонний файл, добавленный в черновик параллельно, прерывает загрузку', async () => {
	let sent = 0;
	await assert.rejects(prepareDraft({
		root, version, publicKey, notesHash,
		readDraft: () => sent ? { ...draft, assets: [{ name: 'other.zip', size: 2 }] } : draft,
		upload: () => { sent++; }
	}), /изменился/);
	assert.equal(sent, 1);
});

test('изменение названия уже отправленного файла прерывает загрузку', async () => {
	const assets = [];
	await assert.rejects(prepareDraft({
		root, version, publicKey, notesHash,
		readDraft: () => ({ ...draft, assets }),
		upload(id, path, { name }) {
			assets.push({ name, label: 'Другое название', size: readFileSync(path).length });
		}
	}), /изменился/);
	assert.equal(assets.length, 1);
});

test('не допускает дубликаты пакетов и небезопасные имена', async () => {
	const file = paths[4];
	writeFileSync(file + '.dmg', 'Лишний');
	try { await assert.rejects(prepare()); } finally { rmSync(file + '.dmg'); }
	renameSync(file, file + ' #.dmg');
	try { await assert.rejects(prepare()); } finally { renameSync(file + ' #.dmg', file); }
});

test('комплект VPS подписан с точным тегом, именем, размером и содержимым образа', async () => {
    const { signVps, verifyVps } = await import('./update-release.mjs');
    const folder = mkdtempSync(join(dir, 'vps-'));
    const image = join(folder, 'MyWork-Server_' + version + '_docker_amd64.tar.gz');
    writeFileSync(image, 'Синтетический образ');
    const pg = 'postgres:17-bookworm@sha256:' + 'd'.repeat(64);
    const signed = await signVps({ image, version, postgres: pg, publicKey, env: signingEnv });
    const data = await verifyVps({ image, version, publicKey, signed });
    assert.equal(data.tag, tag);
    assert.equal(data.name, '13-' + basename(image));
    assert.equal(data.size, readFileSync(image).length);
    assert.equal(data.postgres, pg);
    assert.equal(data.sha256, createHash('sha256').update(readFileSync(image)).digest('hex'));
    for (const bad of [{...signed, signature:''}, {...signed, payload:signed.payload+'x'}]) {
        await assert.rejects(verifyVps({ image, version, publicKey, signed:bad }));
    }
    await assert.rejects(verifyVps({ image, version:'0.1.2', publicKey, signed }));
    writeFileSync(image, 'Синтетический обраЗ');
    await assert.rejects(verifyVps({ image, version, publicKey, signed }));
});
