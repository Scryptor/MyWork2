import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { hash, macFiles, fingerprint } from './release-inputs.mjs';
import { localMac, syncDraft, verifySignatures } from './release-files.mjs';

const version = '0.1.9';
const tag = 'v' + version;
const notes = 'Проверка обновлений\n';
const sha = 'a'.repeat(40);
const publicKey = 'test-key';
const input = { version, tag, notes, sha, tools: 'b'.repeat(40), publicKey, build: 14, run: { run_number: 27 } };
const draft = { id: 8, draft: true, tag_name: tag, prerelease: false, body: notes, assets: [] };
const files = macFiles(version).map(item => ({ ...item, size: 2, digest: 'sha256:' + hash('ok') }));
const assets = files.map((item, i) => ({ ...item, state: 'uploaded', id: 123 + i }));
const staged = { ...draft, assets };
const signed = { tag, sha, build: 14, run: 44, draft: 8, fingerprint: fingerprint(input, staged),
	pubDate: '2026-12-15T13:02:01.123Z' };

test('перед отправкой сверяются исходники, номер сборки, ключ, заметки и сумма каждого пакета', async t => {
	const dir = mkdtempSync(join(tmpdir(), 'mywork-stage-'));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	const source = join(dir, 'source/docs/releases');
	mkdirSync(source, { recursive: true });
	mkdirSync(join(dir, 'mac'));
	for (const { name } of files) writeFileSync(join(dir, 'mac', name), 'ok');
	writeFileSync(join(dir, 'commit'), sha + '\n');
	writeFileSync(join(dir, 'updater.json'), JSON.stringify({ plugins: { updater: { pubkey: publicKey } },
		bundle: { macOS: { bundleVersion: '27' } } }));
	writeFileSync(join(source, version + '.md'), notes);
	writeFileSync(join(dir, 'mac.sha256'), files.map(f => hash('ok') + '  ./' + f.name + '\n').join(''));
	const checked = await localMac(input, dir);
	assert.deepEqual(checked.map(({ path, ...data }) => data), files);
	for (const change of [{ publicKey: 'other' }, { notes: 'другое' }, { run: { run_number: 29 } }, { sha: 'b'.repeat(40) }]) {
		await assert.rejects(localMac({ ...input, ...change }, dir));
	}
	for (const { name } of files) {
		writeFileSync(join(dir, 'mac', name), 'NO');
		await assert.rejects(localMac(input, dir));
		writeFileSync(join(dir, 'mac', name), 'ok');
	}
	writeFileSync(join(dir, 'mac', 'temp'), 'ok');
	await assert.rejects(localMac(input, dir));
});

test('после обрыва догружаются только недостающие файлы и сверяется последняя отправка', async () => {
	const remote = [];
	const sent = [];
	const read = () => ({ ...draft, assets: remote.slice() });
	const upload = file => {
		sent.push(file.name);
		remote.push(assets.find(a => a.name === file.name));
	};
	const start = () => syncDraft(input, draft.id, files, read, upload);
	await assert.rejects(syncDraft(input, draft.id, files, read, file => {
		if (remote.length === 1) throw Error('обрыв соединения');
		upload(file);
	}), /обрыв/);
	assert.equal(remote.length, 1);
	assert.deepEqual(await start(), staged);
	assert.deepEqual(await start(), staged);
	assert.deepEqual(sent, files.map(f => f.name));
	remote.pop();
	await assert.rejects(syncDraft(input, draft.id, files, read, () => {
		remote.push({ ...assets[2], size: 4 });
	}));
});

test('изменение черновика или готового файла останавливает отправку без замены', async () => {
	let writes = 0;
	const reject = async remote => assert.rejects(syncDraft(input, draft.id, files, () => remote, () => { writes++; }));
	for (const change of [{ label: 'замена' }, { size: 1 }, { id: 0 }, { name: 'other' },
		{ state: 'starter' }, { digest: 'sha256:' + 'e'.repeat(64) }]) {
		await reject({ ...draft, assets: [{ ...assets[0], ...change }] });
	}
	for (const change of [{ id: 42 }, { body: 'другое' }, { draft: false }, { assets: [assets[0], assets[0]] }]) {
		await reject({ ...draft, ...change });
	}
	assert.equal(writes, 0);
	let current = { ...draft, assets: [assets[0]] };
	await assert.rejects(syncDraft(input, draft.id, files, () => current, () => {
		current = { ...draft, assets: [{ ...assets[0], id: 99 }, assets[1]] };
	}));
});

test('подписи связаны с заданием, тремя исходными вложениями и неизменным временем манифеста', () => {
	const extra = { ...staged, assets: [...assets, { name: 'latest.json', id: 7 }] };
	verifySignatures(input, extra, signed, 44);
	for (const change of [{ run: 45 }, { tag: 'v0.1.8' }, { sha: 'e'.repeat(40) }, { build: 19 }, { draft: 9 },
		{ fingerprint: 'b'.repeat(64) }, { pubDate: 'вчера' }]) {
		assert.throws(() => verifySignatures(input, extra, { ...signed, ...change }, 44));
	}
	assert.throws(() => verifySignatures(input, { ...staged, assets: assets.with(0, { ...assets[0], id: 777 }) }, signed, 44));
});

test('быстрая сборка Mac повторно использует готовый комплект и отклоняет подмену до новой сборки', async t => {
	const { buildLocally } = await import('./mac-release.mjs');
	const dir = mkdtempSync(join(tmpdir(), 'mac-fast-'));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	let made = 0;
	const compile = (tagName, number, work) => {
		assert.equal(tagName, tag);
		assert.equal(number, 27);
		made++;
		mkdirSync(join(work, 'source/docs/releases'), { recursive: true });
		mkdirSync(join(work, 'mac'));
		for (const f of files) writeFileSync(join(work, 'mac', f.name), 'ok');
		writeFileSync(join(work, 'commit'), sha);
		writeFileSync(join(work, 'tools'), input.tools + '\n');
		writeFileSync(join(work, 'source/docs/releases', version + '.md'), notes);
		writeFileSync(join(work, 'updater.json'), JSON.stringify({ bundle: { macOS: { bundleVersion: '27' } },
			plugins: { updater: { pubkey: publicKey } } }));
		writeFileSync(join(work, 'mac.sha256'), files.map(f => hash('ok') + '  ./' + f.name + '\n').join(''));
	};
	let checked = 0;
	const build = () => buildLocally(input, dir, compile, (built, head) => {
		checked++;
		assert.equal(head, input.tools);
		if (built !== head) throw Error('Чужие инструменты');
	});
	const first = await build();
	assert.equal(first.reused, false);
	assert.ok(first.command.includes('stage v0.1.9 14 '));
	const second = await build();
	assert.equal(second.work, first.work);
	assert.equal(second.reused, true);
	assert.equal(checked, 2);
	writeFileSync(join(first.work, 'tools'), 'c'.repeat(40));
	await assert.rejects(build(), /Чужие инструменты/);
	writeFileSync(join(first.work, 'tools'), input.tools);
	writeFileSync(join(first.work, 'mac', files[0].name), 'wrong');
	await assert.rejects(build());
	assert.equal(made, 1);
});
