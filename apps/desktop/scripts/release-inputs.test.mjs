import { test } from 'node:test';
import assert from 'node:assert/strict';
import { macFiles, fingerprint, verifyBuild, verifyChanges, verifyDraft } from './release-inputs.mjs';

const version = '0.1.9';
const sha = 'a'.repeat(40);
const repo = { full_name: 'Scryptor/MyWork2' };
const run = { id: 128, run_number: 27, repository: repo, head_repository: repo, event: 'workflow_dispatch',
	head_branch: 'main', head_sha: sha, path: '.github/workflows/desktop-release.yml',
	status: 'completed', conclusion: 'success' };
const jobs = [
	'Получить заметки для подписанных сборок', 'windows-x64', 'linux-x64',
	'server-packages / Сверить тег и версии сервера и интерфейса',
	'server-packages / Образ сервера · Linux amd64', 'server-packages / Сервер · linux_x64',
	'server-packages / Сервер · windows_x64'
].map(name => ({ name, conclusion: 'success', head_sha: sha, run_id: run.id,
	steps: [{ name: 'Упаковать и подписать пронумерованные пакеты обновлений Tauri', conclusion: 'success' }] }));
const input = { version, sha, build: run.id, publicKey: 'key', notes: '# Тест\n' };
const draft = { id: 17, tag_name: 'v0.1.9', draft: true, prerelease: false, body: input.notes,
	assets: macFiles(version).map(({ name, label }, index) => ({
		name, label, size: 77, digest: 'sha256:' + String(index).repeat(64), id: index + 10, state: 'uploaded'
	})) };

test('сборка Mac требует инструменты из main без локальных правок', async () => {
	const { verifyTools } = await import('./release-inputs.mjs');
	const clean = { head: sha, main: sha, status: '' };
	verifyTools(clean);
	assert.throws(() => verifyTools({ ...clean, main: 'b'.repeat(40) }), /main/);
	for (const status of [' M apps/desktop/scripts/package-server.py\n', '?? apps/desktop/scripts/local.py\n']) {
		assert.throws(() => verifyTools({ ...clean, status }), /правки/);
	}
});

test('подпись разрешена для исходного запуска с полным набором проверенных задач', () => {
	verifyBuild(input, run, jobs);
	for (const change of [{ id: 12 }, { head_sha: 'f'.repeat(40) }, { repository: { full_name: 'other' } },
		{ head_repository: {} }, { event: 'push' }, { head_branch: 'other' }, { path: 'other' },
		{ status: 'queued' }, { conclusion: 'cancelled' }]) {
		assert.throws(() => verifyBuild(input, { ...run, ...change }, jobs));
	}
	for (const item of jobs) {
		if (['windows-x64', 'linux-x64'].includes(item.name)) {
			const build = { name: 'Собрать пакет', conclusion: 'success' };
			for (const steps of [[build], [build, { ...item.steps[0], conclusion: 'skipped' }]]) {
				assert.throws(() => verifyBuild(input, run, jobs.map(j => j === item ? { ...j, steps } : j)),
					/Пропущена подпись пакета/);
			}
		}
		assert.throws(() => verifyBuild(input, run, jobs.filter(j => j !== item)));
		for (const changes of [{ run_id: 987 }, { head_sha: 'c'.repeat(40) }, { conclusion: 'skipped' }, { steps: [] }]) {
			assert.throws(() => verifyBuild(input, run, jobs.map(j => j === item ? { ...j, ...changes } : j)));
		}
	}
});

test('ошибка исходного запуска блокирует и возобновление выпуска 0.1.9', () => {
	const failed = { ...run, conclusion: 'failure' };
	const legacy = [...jobs, { ...jobs[1], name: 'macos-universal' },
		...['server-packages / Сервер · macos_arm64', 'Подписать описание проверенного образа VPS',
			'Прикрепить проверенные пакеты к черновику'].map((name, i) => ({
			name, head_sha: sha, run_id: run.id, conclusion: i === 0 ? 'cancelled' : 'skipped', steps: []
		}))];
	assert.throws(() => verifyBuild(input, failed, legacy), /ошибки/);
});

test('после тега допустима только доработка инструментов выпуска и документации', () => {
	verifyChanges([]);
	verifyChanges(['apps/desktop/scripts/versions.mjs', 'apps/desktop/scripts/versions.test.mjs']);
	verifyChanges(['AGENTS.md', '.github/workflows/sign-release.yml', 'docs/update-release.md',
		'docs/superpowers/plans/2026-12-15-local-macos-releases.md', 'apps/desktop/scripts/mac-release.mjs']);
	for (const file of ['Cargo.toml', 'crates/mw-core/src/lib.rs', 'apps/ui/package.json',
		'apps/desktop/src-tauri/Info.plist', 'apps/desktop/package-lock.json', 'deploy/vps/vps.py',
		'docs/releases/0.1.9.md', 'apps/desktop/scripts/check-licenses.mjs', 'docs/../deploy/create-db.sh']) {
		assert.throws(() => verifyChanges([file]));
	}
});

test('опись привязана к коммиту, черновику, ключу, запуску, заметкам и каждому файлу', () => {
	const hash = fingerprint(input, draft);
	assert.match(hash, /^[a-f0-9]{64}$/);
	assert.equal(hash, fingerprint(input, { ...draft, assets: draft.assets.toReversed() }));
	assert.notEqual(hash, fingerprint(input, { ...draft, id: 18 }));
	for (const change of [{ sha: 'b'.repeat(40) }, { publicKey: 'other' }, { build: 49 }]) {
		assert.notEqual(hash, fingerprint({ ...input, ...change }, draft));
	}
	assert.notEqual(hash, fingerprint({ ...input, notes: 'другое' }, { ...draft, body: 'другое' }));
	for (const index of [0, 1, 2]) {
		for (const change of [{ size: 999 }, { digest: 'sha256:' + 'e'.repeat(64) }, { id: 518 }]) {
			const assets = draft.assets.with(index, { ...draft.assets[index], ...change });
			assert.notEqual(hash, fingerprint(input, { ...draft, assets }));
		}
	}
});

test('неполный комплект, лишний файл, неверный канал или номер блокируют подпись', () => {
	assert.deepEqual(draft.assets.map(a => a.name.slice(0, 2)), ['02', '12', '90']);
	for (const change of [{ id: 0 }, { tag_name: 'v0.1.8' }, { draft: false }, { prerelease: true }, { body: 'правка' }]) {
		assert.throws(() => verifyDraft(input, { ...draft, ...change }));
	}
	for (const change of [{ name: 'file' }, { label: 'wrong' }, { size: 0 }, { size: 512 * 1024 ** 2 + 1 },
		{ digest: 'sha1:123' }, { state: 'starter' }, { id: 0 }]) {
		assert.throws(() => fingerprint(input, { ...draft, assets: draft.assets.with(1, { ...draft.assets[1], ...change }) }));
	}
	for (const assets of [draft.assets.slice(1), [...draft.assets, draft.assets[0]], draft.assets.with(1, draft.assets[0])]) {
		assert.throws(() => fingerprint(input, { ...draft, assets }));
	}
});
