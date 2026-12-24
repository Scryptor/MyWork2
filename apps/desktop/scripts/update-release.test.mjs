// Проверки без публикации. Ключ Tauri одноразовый, существует только во временной папке.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { after, afterEach, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { checkNotesFile, manifestFiles, releaseConfig, saveNotes, stagePackages, signPackages } from './update-release.mjs';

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
	for (const [platform, name, folder] of files) {
		mkdirSync(join(bundle, folder), { recursive: true });
		const file = join(bundle, folder, name.slice(3));
		writeFileSync(file, 'Синтетическая сборка ' + platform);
	}
	for (const platform of new Set(files.map(([platform]) => platform))) {
		const folder = join(root, 'mywork-' + platform);
		const sums = await stagePackages({ bundle, output: folder, platform, version });
		await signPackages({ folder, platform, version, publicKey, sums, env: signingEnv });
	}
});

const config = (changes = {}) => releaseConfig({ ...source, publicKey, tagSha: source.sha, ...changes });
const manifestInput = (changes = {}) => ({ root, version, publicKey, body, pubDate: '2026-12-15T13:02:01.123Z', ...changes });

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

test('подпись разрешена только для доверенного коммита с совпадающими SemVer и ключом', () => {
	assert.equal(config().bundle.createUpdaterArtifacts, false);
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

test('отказывается от подписи при изменении пакета, описи или состава файлов', async () => {
	const [platform, name] = files[0];
	const folder = join(dir, 'modified');
	const sums = await stagePackages({ bundle, output: folder, platform, version });
	const sign = (manifest = sums) => signPackages({ folder, platform, version, publicKey, sums: manifest, env: signingEnv });
	const path = join(folder, name);
	assert.deepEqual(Object.keys(sums).sort(), [files[3][1], name]);
	assert.equal(sums[name], createHash('sha256').update(readFileSync(path)).digest('hex'));
	await assert.rejects(sign({ ...sums, extra: sums[name] }), /состав/i);
	await assert.rejects(sign({ [name]: sums[name] }), /состав/i);
	writeFileSync(join(folder, 'extra'), 'лишний файл');
	await assert.rejects(sign(), /состав/i);
	rmSync(join(folder, 'extra'));
	writeFileSync(path, 'Подмена');
	await assert.rejects(sign(), /изменился/i);
	// До проверки всех файлов не подписываем даже первый (DEB).
	assert.throws(() => readFileSync(join(folder, files[3][1] + '.sig')), { code: 'ENOENT' });
});

test('нумерует файлы с русскими названиями и завершает список манифестом', async () => {
	const packages = await manifestFiles(manifestInput());
	const sent = packages.map(item => item.name);
	const last = packages.at(-1);
	assert.equal(last.label, 'Служебный файл обновлений MyWork (latest.json)');
	const manifest = JSON.parse(readFileSync(last.path, 'utf8'));
	for (const { path, name, label } of packages.slice(0, -1)) {
		assert.ok(label.startsWith(name.slice(0, 2) + ' · '));
		assert.match(label, /[А-Яа-яЁё]/u);
		assert.equal(basename(path).slice(3), name.slice(3));
	}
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

test('пропуск нумерации, неверный номер и отсутствие подписи DEB исключают создание манифеста', async () => {
	const file = paths[4];
	for (const prefix of ['', '03-']) {
		const other = join(root, 'mywork-macos-universal', prefix + basename(file).slice(3));
		renameSync(file, other);
		try { await assert.rejects(manifestFiles(manifestInput())); }
		finally { renameSync(other, file); }
	}
	const signature = paths[3] + '.sig';
	renameSync(signature, join(dir, 'backup.sig'));
	try { await assert.rejects(manifestFiles(manifestInput())); }
	finally { renameSync(join(dir, 'backup.sig'), signature); }
});

test('заметки читаются только из пустого черновика с верным тегом и каналом', () => {
	for (const change of [
		{ draft: false }, { assets: [{ name: 'exists' }] }, { tag_name: 'v0.1.0' }, { prerelease: false },
		{ body: 'English' }, { body: 'я'.repeat(131073) }
	]) assert.throws(() => saveNotes({ ...draft, ...change }, version, join(dir, 'rejected.md')), /черновик|описание/);
});

test('подпись из другого выпуска или от другого ключа не подходит', async () => {
	await assert.rejects(manifestFiles(manifestInput({ version: '0.1.2-beta.1' })), /версии/);
	const lines = Buffer.from(publicKey, 'base64').toString().split('\n');
	const bytes = Buffer.from(lines[1], 'base64');
	bytes[10] ^= 1;
	lines[1] = bytes.toString('base64');
	const other = Buffer.from(lines.join('\n')).toString('base64');
	await assert.rejects(manifestFiles(manifestInput({ publicKey: other })), /подписи/);
});

test('нет подписи, подмена пакета, подписи или версии останавливают создание манифеста', async () => {
	const file = paths[0];
	const signature = readFileSync(file + '.sig', 'utf8');
	const original = readFileSync(file);
	const text = Buffer.from(signature, 'base64').toString('utf8');
	assert.ok(text.includes('\tversion:' + version));
	try {
		rmSync(file + '.sig');
		await assert.rejects(manifestFiles(manifestInput()));
		for (const bad of [text.replace('version:' + version, 'version:0.1.2'), text.replace('timestamp:', 'bad:'), '']) {
			writeFileSync(file + '.sig', Buffer.from(bad).toString('base64'));
			await assert.rejects(manifestFiles(manifestInput()));
		}
		writeFileSync(file + '.sig', signature);
		writeFileSync(file, 'Подмена');
		await assert.rejects(manifestFiles(manifestInput()));
	} finally {
		writeFileSync(file, original);
		writeFileSync(file + '.sig', signature);
	}
});

test('не допускает дубликаты пакетов и небезопасные имена', async () => {
	const file = paths[4];
	writeFileSync(file + '.dmg', 'Лишний');
	try { await assert.rejects(manifestFiles(manifestInput())); } finally { rmSync(file + '.dmg'); }
	renameSync(file, file + ' #.dmg');
	try { await assert.rejects(manifestFiles(manifestInput())); } finally { renameSync(file + ' #.dmg', file); }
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

test('Linux подписывает только проверенный архив обновления Mac, не выполняя его', async () => {
	const { signMacArchive, fileHash } = await import('./update-release.mjs');
	const path = join(dir, '90-MyWork.app.tar.gz');
	writeFileSync(path, 'Вымышленный архив Mac');
	const sha256 = (await fileHash(path, 'sha256')).toString('hex');
	const args = { path, sha256, version, publicKey, env: signingEnv };
	await assert.rejects(signMacArchive({ ...args, sha256: '0'.repeat(64) }), /архив/i);
	await assert.rejects(signMacArchive({ ...args, path: join(dir, 'другое') }), /архив/i);
	const signature = await signMacArchive(args);
	assert.equal(signature, readFileSync(path + '.sig', 'utf8'));
	const message = Buffer.from(signature, 'base64').toString('utf8');
	assert.ok(message.includes('file:90-MyWork.app.tar.gz\tversion:' + version));
	await assert.rejects(signMacArchive(args), /подпис/i);
});

test('Linux подписывает именно сверенный архив и описание образа, секреты отделены от загрузки', async () => {
	const { signVerified, checkEnvironment } = await import('./sign-release.mjs');
	const { fingerprint, hash, macFiles } = await import('./release-inputs.mjs');
	const input = { ...source, build: 108, publicKey, notes: body };
	const archive = 'Локальная сборка';
	const docker = 'Вымышленный образ';
	const postgres = 'postgres:17-bookworm@sha256:' + 'b'.repeat(64);
	const snapshot = { ...draft, assets: macFiles(version).map(({ name, label }, i) => ({
		name, label, size: Buffer.byteLength(archive), digest: 'sha256:' + hash(archive), state: 'uploaded', id: 33 + i
	})) };
	const receipt = { input, draft: snapshot, imageHash: hash(docker), postgres };
	const env = { GITHUB_REPOSITORY: source.repository, GITHUB_REF: source.ref, GITHUB_SHA: 'b'.repeat(40),
		GITHUB_EVENT_NAME: 'workflow_dispatch', GITHUB_RUN_ID: '210', RUNNER_OS: 'Linux', RELEASE_TAG: tag,
		BUILD_RUN_ID: '108', DRAFT_ID: '8', MAC_FINGERPRINT: fingerprint(input, snapshot),
		MW_UPDATER_PUBLIC_KEY: publicKey, PATH: process.env.PATH,
		TAURI_SIGNING_PRIVATE_KEY_PASSWORD: signingEnv.TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
		TAURI_SIGNING_PRIVATE_KEY: signingEnv.TAURI_SIGNING_PRIVATE_KEY };
	checkEnvironment(env, 'sign');
	for (const bad of [{ GITHUB_REF: 'refs/heads/test' }, { GITHUB_REPOSITORY: 'other' }, { GH_TOKEN: 'test' },
		{ RUNNER_OS: 'macOS' }, { MAC_FINGERPRINT: 'oops' }, { GITHUB_EVENT_NAME: 'push' }]) {
		assert.throws(() => checkEnvironment({ ...env, ...bad }, 'sign'));
	}
	assert.throws(() => checkEnvironment({ ...env, GH_TOKEN: 'test' }, 'verify'));
	const attempt = (changes = {}, local = archive, image = docker) => {
		const folder = mkdtempSync(join(dir, 'sign-'));
		mkdirSync(join(folder, 'docker'));
		writeFileSync(join(folder, '90-MyWork.app.tar.gz'), local);
		writeFileSync(join(folder, 'docker', 'MyWork-Server_' + version + '_docker_amd64.tar.gz'), image);
		return signVerified(folder, receipt, { ...env, ...changes });
	};
	for (const bad of [{ BUILD_RUN_ID: '109' }, { DRAFT_ID: '7' }, { RELEASE_TAG: 'v0.1.1' },
		{ MW_UPDATER_PUBLIC_KEY: 'other' }, { MAC_FINGERPRINT: 'e'.repeat(64) }]) {
		await assert.rejects(attempt(bad));
	}
	await assert.rejects(attempt({}, 'замена'));
	await assert.rejects(attempt({}, archive, 'другой образ'));
	const signed = await attempt();
	assert.equal(JSON.parse(signed.diagnostics.payload).tag, tag);
	assert.equal(JSON.parse(signed.diagnostics.payload).size, 41329608);
	assert.equal(signed.fingerprint, env.MAC_FINGERPRINT);
	assert.equal(signed.run, 210);
	assert.equal(signed.draft, 8);
	assert.equal(signed.build, 108);
	assert.equal(signed.sha, source.sha);
	assert.equal(signed.tag, tag);
	assert.equal(JSON.parse(signed.vps.payload).sha256, hash(docker));
	assert.equal(JSON.parse(signed.vps.payload).postgres, postgres);
	assert.ok(Buffer.from(signed.mac, 'base64').toString().includes('file:90-MyWork.app.tar.gz'));
	assert.equal(new Date(signed.pubDate).toISOString(), signed.pubDate);
	assert.ok(!JSON.stringify(signed).includes(env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD));
});

const testKit = () => {
	const fixture = (name, value) => ({ name, size: Buffer.byteLength(value),
		sha256: createHash('sha256').update(value).digest('hex') });
	return {
		version: '0.2.0',
		zip: fixture('MyWorkDiagnostics-0.2.0-win-x64-trial.zip', 'учебный комплект'),
		guide: fixture('MyWorkDiagnostics-0.2.0-guide.pdf', 'памятка'),
		read: item => Buffer.from(item.name.endsWith('.zip') ? 'учебный комплект' : 'памятка')
	};
};

test('изменённый архив или памятка диагностики останавливают выдачу комплекта', async () => {
	const { checkedBytes, kit } = await import('./diagnostics-kit.mjs');
	const sample = testKit();
	assert.equal(kit.zip.size, 41329608);
	assert.equal(kit.zip.sha256, 'f5bdc8e8d82fa156e04134c58f7933ca6251fc74b1d0957ca8056d0fdf732682');
	for (const item of [sample.zip, sample.guide]) {
		const bytes = sample.read(item);
		assert.deepEqual(checkedBytes(item, bytes), bytes);
		assert.throws(() => checkedBytes(item, bytes.subarray(1)));
		assert.throws(() => checkedBytes(item, Buffer.alloc(bytes.length)));
	}
});

test('полный выпуск содержит 18 файлов, проверенные подписи и отдельную опись диагностики', async () => {
	const { cpSync } = await import('node:fs');
	const { assemble } = await import('./release-files.mjs');
	const { hash, macFiles, serverFiles } = await import('./release-inputs.mjs');
	const { signVps, signDiagnostics } = await import('./update-release.mjs');
	const kit = testKit();
	const diagnostics = await signDiagnostics({ folder: mkdtempSync(join(dir, 'kit-')), kit, tag, publicKey, env: signingEnv });
	const input = { version, tag, sha: source.sha, build: 108, publicKey, notes: body };
	const staged = macFiles(version).map(item => {
		const path = item.name.startsWith('12-') ? join(dir, item.name) : join(root, 'mywork-macos-universal', item.name);
		if (item.name.startsWith('12-')) writeFileSync(path, 'Сервер Mac');
		const bytes = readFileSync(path);
		return { ...item, path, digest: 'sha256:' + hash(bytes), size: bytes.length };
	});
	const docker = mkdtempSync(join(dir, 'vps-test-'));
	const name = 'MyWork-Server_' + version + '_docker_amd64.tar.gz';
	const image = join(docker, name);
	const postgres = 'postgres:17-bookworm@sha256:' + 'c'.repeat(64);
	writeFileSync(image, 'Образ для сервера');
	const vps = await signVps({ image, version, postgres, publicKey, env: signingEnv });
	const signed = { diagnostics, mac: readFileSync(paths[2] + '.sig', 'utf8'), vps, pubDate: '2026-12-15T13:02:01.123Z' };
	const attempt = (changes = {}, modify = () => {}) => {
		const folder = mkdtempSync(join(dir, 'final-'));
		for (const [i, platform] of ['windows_x64', 'linux_x64'].entries()) {
			const pkg = 'mywork-' + platform.replace('_', '-');
			cpSync(join(root, pkg), join(folder, pkg), { recursive: true });
			const server = join(folder, 'mywork-server-' + platform);
			mkdirSync(server);
			writeFileSync(join(server, serverFiles(version)[i].name.slice(3)), 'Сервер ' + platform);
		}
		mkdirSync(join(folder, 'mywork-vps'));
		cpSync(image, join(folder, 'mywork-vps', name));
		writeFileSync(join(folder, 'mywork-vps', 'postgres-image.txt'), postgres + '\n');
		modify(folder);
		return assemble(input, staged, { ...signed, ...changes }, folder, kit);
	};
	const packages = await attempt();
	assert.equal(packages.length, 18);
	const meta = JSON.parse(readFileSync(packages.find(f => f.name === 'diagnostics.json').path, 'utf8'));
	assert.deepEqual(meta, diagnostics);
	assert.deepEqual(JSON.parse(meta.payload), { kind: 'mywork-diagnostics-v1', version: kit.version,
		size: kit.zip.size, sha256: kit.zip.sha256, signed: false, tag, name: kit.zip.name });
	assert.ok(Buffer.from(meta.signature, 'base64').toString().includes('file:diagnostics-manifest.json\tversion:0.2.0'));
	await assert.rejects(attempt({ diagnostics: { ...diagnostics, signature: vps.signature } }));
	await assert.rejects(attempt({ diagnostics: { ...diagnostics, payload: diagnostics.payload.replace(tag, 'v1.0.0') } }));
	await assert.rejects(attempt({ diagnostics: undefined }));
	assert.deepEqual(packages.map(f => f.name.slice(0, 2)).sort(),
		['01','02','03','04','10','11','12','13','90','91','92','93','94','99','My','My','di','la']);
	const sums = readFileSync(packages.find(f => f.name.startsWith('99-')).path, 'utf8');
	assert.equal(sums.trimEnd().split('\n').length, 17);
	for (const file of packages) {
		assert.equal(basename(file.path), file.name);
		assert.match(file.label, /[а-яА-Я]/);
		assert.equal(file.digest, 'sha256:' + hash(readFileSync(file.path)));
		assert.equal(sums.includes(file.digest.slice(7) + '  ' + file.name + '\n'), !file.name.startsWith('99-'));
	}
	const manifest = JSON.parse(readFileSync(packages.find(f => f.name === 'latest.json').path, 'utf8'));
	assert.equal(manifest.pub_date, signed.pubDate);
	assert.deepEqual(manifest.vps, vps);
	assert.equal(manifest.notes, body);
	assert.equal(manifest.platforms['darwin-x86_64'].signature, signed.mac);
	assert.deepEqual((await attempt()).map(f => f.digest), packages.map(f => f.digest));
	await assert.rejects(attempt({ mac: readFileSync(paths[0] + '.sig', 'utf8') }));
	await assert.rejects(attempt({}, folder => writeFileSync(join(folder, 'mywork-vps', name), 'другой образ')));
	await assert.rejects(attempt({}, folder => writeFileSync(join(folder, 'mywork-vps/postgres-image.txt'), 'другая версия')));
	await assert.rejects(attempt({}, folder => writeFileSync(join(folder, 'mywork-windows-x64', files[1][1]), 'замена')));
});

test('клиент от подготовки Mac до дозагрузки того же выпуска с тем же запуском подписи', async () => {
	const { cpSync, readdirSync } = await import('node:fs');
	const { runRelease } = await import('./mac-release.mjs');
	const { macFiles, hash, serverFiles } = await import('./release-inputs.mjs');
	const { signVps, signDiagnostics } = await import('./update-release.mjs');
	const kit = testKit();
	const diagnostics = await signDiagnostics({ folder: mkdtempSync(join(dir, 'kit-')), kit, tag, publicKey, env: signingEnv });
	const input = { ...source, tools: 'e'.repeat(40), build: 115, run: { id: 115, run_number: 4 }, notes: body, publicKey };
	const work = mkdtempSync(join(dir, 'cli-'));
	mkdirSync(join(work, 'source/docs/releases'), { recursive: true });
	writeFileSync(join(work, 'commit'), input.sha);
	writeFileSync(join(work, 'tools'), input.tools + '\n');
	writeFileSync(join(work, 'source/docs/releases', version + '.md'), body);
	writeFileSync(join(work, 'updater.json'), JSON.stringify({ plugins: { updater: { pubkey: publicKey } },
		bundle: { macOS: { bundleVersion: '4' } } }));
	mkdirSync(join(work, 'mac'));
	const checksums = macFiles(version).map(({ name }) => {
		const file = join(work, 'mac', name);
		if (name.startsWith('12-')) writeFileSync(file, 'Сервер Mac');
		else cpSync(join(root, 'mywork-macos-universal', name), file);
		return hash(readFileSync(file)) + '  ./' + name + '\n';
	});
	writeFileSync(join(work, 'mac.sha256'), checksums.join(''));
	const image = join(work, 'MyWork-Server_' + version + '_docker_amd64.tar.gz');
	const postgres = 'postgres:17-bookworm@sha256:' + 'b'.repeat(64);
	writeFileSync(image, 'Образ для сервера');
	const vps = await signVps({ image, version, postgres, publicKey, env: signingEnv });
	const remote = { ...draft, assets: [] };
	let signed, failed = false;
	const github = {
		kit,
		localContext(t, b) { assert.equal(t, tag); assert.equal(b, 115); return input; },
		sameTools(built, head) { assert.equal(head, input.tools); if (built !== head) throw Error('Чужие инструменты'); },
		findDraft: () => structuredClone(remote),
		getDraft: () => structuredClone(remote),
		getSigningRun: (_, n) => ({ id: n }),
		artifacts: () => [],
		verifyNotes: () => {},
		unpack(run, entries, name, expected, cache, target) {
			mkdirSync(target);
			if (name === 'mywork-release-signatures') {
				assert.equal(run.id, 116);
				writeFileSync(join(target, 'signatures.json'), JSON.stringify(signed));
			} else {
				assert.equal(run.id, 115);
				if (name === 'mywork-server-docker-amd64') {
					cpSync(image, join(target, basename(image)));
					writeFileSync(join(target, 'postgres-image.txt'), postgres);
				} else if (name.startsWith('mywork-server-')) {
					const key = name.endsWith('windows_x64') ? 0 : 1;
					writeFileSync(join(target, serverFiles(version)[key].name.slice(3)), name);
				} else {
					cpSync(join(root, name), target, { recursive: true });
				}
			}
			assert.deepEqual(readdirSync(target).sort(), [...expected].sort());
		},
		upload(id, { path, name, label }) {
			assert.equal(id, draft.id);
			assert.ok(!remote.assets.some(a => a.name === name));
			if (!failed && remote.assets.length === 9) {
				failed = true;
				throw Error('обрыв соединения');
			}
			const bytes = readFileSync(path);
			remote.assets.push({ id: 100 + remote.assets.length, name, label, size: bytes.length,
				digest: 'sha256:' + hash(bytes), state: 'uploaded' });
		}
	};
	const stage = () => runRelease(['stage', tag, '115', work], github);
	const complete = () => runRelease(['complete', tag, '115', work, '116'], github);
	await assert.rejects(runRelease(['complete', tag, '115', work], github));
	await assert.rejects(runRelease(['unknown', tag, '115', work], github));
	writeFileSync(join(work, 'tools'), 'c'.repeat(40));
	await assert.rejects(stage(), /Чужие инструменты/);
	assert.equal(remote.assets.length, 0);
	writeFileSync(join(work, 'tools'), input.tools);
	const { fingerprint, command } = await stage();
	assert.equal(remote.assets.length, 3);
	assert.equal((await stage()).fingerprint, fingerprint);
	assert.ok(command.includes('--ref main') && command.includes('draft=8') && command.includes('build=115'));
	signed = { diagnostics, tag, sha: input.sha, build: 115, draft: 8, run: 116, fingerprint: hash('другой'),
		pubDate: new Date().toISOString(), mac: readFileSync(paths[2] + '.sig', 'utf8'), vps };
	await assert.rejects(complete());
	assert.equal(remote.assets.length, 3);
	signed.fingerprint = fingerprint;
	await assert.rejects(complete(), /обрыв/);
	assert.equal(remote.assets.length, 9);
	const finished = await complete();
	assert.equal(remote.assets.length, 18);
	assert.deepEqual(finished.draft, remote);
	assert.equal(readdirSync(join(finished.root, 'files')).length, 18);
	assert.deepEqual((await complete()).draft, remote);
	await assert.rejects(stage());
});
