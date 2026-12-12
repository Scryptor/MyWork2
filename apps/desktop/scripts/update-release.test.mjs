// Проверки без публикации. Ключ Tauri одноразовый, существует только во временной папке.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { after, afterEach, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { checkNotesFile, prepareDraft, releaseConfig, saveNotes } from './update-release.mjs';

const version = '0.1.1-beta.1';
const tag = 'v' + version;
const body = '## Печать\r\n\r\n- **Готово** — и в сети.\r\n';
const notesHash = createHash('sha256').update(body).digest('hex');
const draft = { id: 8, draft: true, tag_name: tag, prerelease: true, body, assets: [] };
const files = [
	['linux-x64', 'MyWork_0.1.1-beta.1_amd64.AppImage'],
	['windows-x64', 'MyWork_0.1.1-beta.1_x64-setup.exe'],
	['macos-universal', 'MyWork.app.tar.gz'],
	['linux-x64', 'MyWork_0.1.1-beta.1_amd64.deb'],
	['macos-universal', 'MyWork_0.1.1-beta.1_universal.dmg']
];
const tauri = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url));
const dir = mkdtempSync(join(tmpdir(), 'mywork-update-'));
const root = join(dir, 'assets');
const paths = files.map(([platform, name]) => join(root, 'mywork-' + platform, name));
const source = { version, tag, sha: 'a'.repeat(40), repository: 'Scryptor/MyWork2', ref: 'refs/heads/main' };
let publicKey;

after(() => rmSync(dir, { recursive: true, force: true }));
afterEach(() => rmSync(join(root, 'latest.json'), { force: true }));
before(() => {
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
	for (const [i, file] of paths.entries()) {
		mkdirSync(join(root, 'mywork-' + files[i][0]), { recursive: true });
		writeFileSync(file, 'Синтетический файл ' + i);
		if (i < 4) signer('sign', '--app-version', version, '--private-key-path', key, file);
	}
});

const config = (changes = {}) => releaseConfig({ ...source, publicKey, tagSha: source.sha, ...changes });
function prepare(release = draft, upload = () => {}) {
	const assets = [...release.assets];
	return prepareDraft({
		root, version, publicKey, notesHash, readDraft: () => ({ ...release, assets }),
		upload(id, path) {
			upload(id, path);
			assets.push({ name: basename(path), size: readFileSync(path).length });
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

test('применяет штатные подписи Tauri к четырём платформам и сохраняет Markdown без изменений', async () => {
	const sent = [];
	let manifest;
	await prepare(draft, (id, path) => {
		assert.equal(id, draft.id);
		sent.push(basename(path));
		if (basename(path) === 'latest.json') manifest = JSON.parse(readFileSync(path, 'utf8'));
	});
	assert.equal(sent.at(-1), 'latest.json');
	assert.deepEqual(sent.slice(0, -1).sort(), [
		...paths.map(path => basename(path)), ...paths.slice(0, 4).map(path => basename(path) + '.sig')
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

test('не допускает дубликаты пакетов и небезопасные имена', async () => {
	const file = paths[4];
	writeFileSync(file + '.dmg', 'Лишний');
	try { await assert.rejects(prepare()); } finally { rmSync(file + '.dmg'); }
	renameSync(file, file + ' #.dmg');
	try { await assert.rejects(prepare()); } finally { renameSync(file + ' #.dmg', file); }
});
