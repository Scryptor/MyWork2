import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { artifact, downloadArgs, extract, id, signingRun, verifyHead } from './release-github.mjs';

const sha = 'a'.repeat(40);
const repo = { full_name: 'Scryptor/MyWork2' };
const run = { id: 35, repository: repo, head_repository: repo, head_branch: 'main', head_sha: sha,
	path: '.github/workflows/sign-release.yml', event: 'workflow_dispatch', status: 'completed', conclusion: 'success' };
const item = { id: 907, name: 'mywork-release-signatures', digest: 'sha256:' + 'b'.repeat(64),
	size_in_bytes: 123, expired: false, workflow_run: { id: run.id, head_sha: sha } };

test('в команду принимаются только целые номера запуска и черновика', () => {
	assert.equal(id('76'), 76);
	for (const value of ['3e2', '1.0', '00', '0', '-1', '1/2', '3 ', '9007199254740992', undefined]) {
		assert.throws(() => id(value));
	}
});

test('проверяем подписавший запуск, включая репозиторий исходной ветки и сам сценарий', () => {
	signingRun(run, run.id);
	for (const change of [{ id: 55 }, { repository: {} }, { head_repository: {} }, { head_branch: 'test' },
		{ head_sha: 'abc' }, { path: 'other' }, { status: 'running' }, { conclusion: 'failure' }, { event: 'push' }]) {
		assert.throws(() => signingRun({ ...run, ...change }, run.id));
	}
});

test('используем только подписывающий коммит, содержащий исходный тег без правок программы', () => {
	const head = 'f'.repeat(40);
	const git = (...args) => {
		if (args[0] === 'merge-base') {
			assert.deepEqual(args, ['merge-base', '--is-ancestor', sha, head]);
			return '';
		}
		assert.deepEqual(args, ['diff', '--name-only', '-z', '--no-renames', sha, head, '--']);
		return 'AGENTS.md\0';
	};
	verifyHead(sha, head, git);
	let calls = 0;
	const record = () => { calls++; return ''; };
	for (const pair of [[sha, 'not-a-commit'], ['short', head]]) {
		assert.throws(() => verifyHead(...pair, record), /Неизвестен коммит/);
	}
	assert.equal(calls, 0);
	assert.throws(() => verifyHead(sha, head, () => { throw Error('вне истории'); }));
	assert.throws(() => verifyHead(sha, head, () => 'AGENTS.md\0apps/ui/src/ui.ts\0'));
});

test('комплект Mac годится, пока не менялись сборщик и упаковщик', async () => {
	const { sameTools } = await import('./release-github.mjs');
	const head = 'f'.repeat(40);
	const diff = file => (...args) => {
		if (args[0] === 'merge-base') {
			assert.deepEqual(args, ['merge-base', '--is-ancestor', sha, head]);
			return '';
		}
		assert.deepEqual(args, ['diff', '--name-only', '-z', '--no-renames', sha, head, '--']);
		return file + '\0';
	};
	sameTools(sha, sha, () => '');
	sameTools(sha, head, diff('docs/update-release.md'));
	sameTools(sha, head, diff('apps/desktop/scripts/verify-macos.sh'));
	for (const file of ['build-macos.sh', 'package-server.py']) {
		assert.throws(() => sameTools(sha, head, diff('apps/desktop/scripts/' + file)), /Соберите комплект Mac заново/);
	}
	assert.throws(() => sameTools(sha, head, () => { throw Error('вне истории'); }), /Соберите комплект Mac заново/);
	assert.throws(() => sameTools('не коммит', head, () => ''), /Соберите комплект Mac заново/);
});

test('запрещаем пропуски, дубликаты и непроверенные артефакты GitHub', () => {
	const pick = items => artifact(run, items, item.name);
	assert.equal(pick([item]), item);
	for (const items of [[], [item, item]]) assert.throws(() => pick(items));
	for (const change of [{ expired: true }, { name: 'other' }, { digest: 'bad' }, { size_in_bytes: 0 },
		{ workflow_run: { id: 5, head_sha: sha } }, { workflow_run: { id: run.id, head_sha: 'b'.repeat(40) } }]) {
		assert.throws(() => pick([{ ...item, ...change }]));
	}
});

test('из архива действий берём только обычные файлы с ожидаемыми именами', t => {
	const dir = mkdtempSync(join(tmpdir(), 'mywork-zip-'));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	const zip = join(dir, 'test.zip');
	const fixture = (names, kind = 'file') => execFileSync('python3', ['-c', [
		'import stat,sys,zipfile',
		'with zipfile.ZipFile(sys.argv[1], "w") as archive:',
		'    for name in sys.argv[3:]:',
		'        entry = zipfile.ZipInfo(name)',
		'        if sys.argv[2] == "link": entry.external_attr = (stat.S_IFLNK | 0o777) << 16',
		'        archive.writestr(entry, "" if sys.argv[2] == "empty" else "ok")'
	].join('\n'), zip, kind, ...names], { stdio: 'ignore' });
	const expected = ['x.bin'];
	const wrong = join(dir, 'wrong');
	for (const names of [['../x.bin'], ['x.bin', 'y.bin'], ['x.bin', 'x.bin'], ['inner/x.bin']]) {
		fixture(names);
		assert.throws(() => extract(zip, wrong, expected), /Неожиданный состав ZIP/);
		assert.ok(!existsSync(wrong));
	}
	for (const kind of ['empty', 'link']) {
		fixture(expected, kind);
		assert.throws(() => extract(zip, wrong, expected), /Неверное имя, размер или тип файла/);
		assert.ok(!existsSync(wrong));
	}
	fixture(expected);
	extract(zip, join(dir, 'good'), expected);
	assert.equal(readFileSync(join(dir, 'good/x.bin'), 'utf8'), 'ok');
});

test('для артефактов Actions нужен обычный запрос, для вложений черновика — бинарный', () => {
	const zip = downloadArgs('actions/artifacts/8/zip');
	const file = downloadArgs('releases/assets/8');
	assert.ok(!zip.includes('Accept: application/octet-stream'));
	assert.ok(file.includes('Accept: application/octet-stream'));
	assert.equal(zip.at(-1), 'repos/Scryptor/MyWork2/actions/artifacts/8/zip');
	assert.equal(file.at(-1), 'repos/Scryptor/MyWork2/releases/assets/8');
});

test('отправка адресуется проверенному номеру черновика и сохраняет русскую подпись', async () => {
	const { uploadArgs } = await import('./release-github.mjs');
	const args = uploadArgs(908, { path: '/tmp/02.dmg', name: '02.dmg', label: '02 · Образ' });
	const url = new URL(args.at(-1));
	assert.equal(url.origin, 'https://uploads.github.com');
	assert.equal(url.pathname, '/repos/Scryptor/MyWork2/releases/908/assets');
	assert.equal(url.searchParams.get('label'), '02 · Образ');
	assert.equal(url.searchParams.get('name'), '02.dmg');
	assert.ok(args.includes('/tmp/02.dmg'));
});

test('быстрая сборка Mac выбирает один запуск draft для тега, не дожидаясь завершения GitHub', async () => {
	const { findMacRun } = await import('./release-github.mjs');
	const build = { ...run, path: '.github/workflows/desktop-release.yml', run_number: 4, status: 'in_progress', conclusion: null };
	const notes = { name: 'Получить заметки для подписанных сборок', conclusion: null, status: 'in_progress' };
	const read = (runs, job = notes) => path => {
		if (path.endsWith('/jobs?per_page=100')) return { jobs: [job] };
		if (path.startsWith('actions/runs/')) return runs.find(r => r.id === Number(path.split('/')[2]));
		return { workflow_runs: runs, total_count: runs.length };
	};
	const other = { ...build, id: build.id + 1 };
	assert.equal(findMacRun(sha, undefined, read([build])).run_number, 4);
	assert.equal(findMacRun(sha, String(build.id), read([other, build])).id, build.id);
	for (const rows of [[], [build, other], [{ ...build, head_sha: 'f'.repeat(40) }],
		[{ ...build, head_branch: 'dev' }], [{ ...build, path: run.path }], [{ ...build, conclusion: 'failure' }]]) {
		assert.throws(() => findMacRun(sha, undefined, read(rows)));
	}
	assert.throws(() => findMacRun(sha, undefined, read([build], { ...notes, conclusion: 'skipped' })));
});
