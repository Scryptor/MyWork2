import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { diff, selectBase } from './changes.mjs';

function history(t) {
  const cwd = mkdtempSync(join(tmpdir(), 'mw-history-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => execFileSync('git', args, { cwd, encoding: 'utf8' }).trim();
  git('init', '-q', '-b', 'main');
  const put = (file, value = file) => writeFileSync(join(cwd, file), value);
  const commit = () => {
    git('add', '-A');
    git(
      '-c',
      'user.name=MyWork',
      '-c',
      'user.email=test@example.test',
      '-c',
      'commit.gpgSign=false',
      'commit',
      '-qm',
      'test'
    );
    return git('rev-parse', 'HEAD');
  };
  put('component');
  const base = commit();
  return { cwd, git, put, commit, base };
}

test('отменённая, неуспешная или чужая сборка не стирает правки с прошлого успеха', (t) => {
  const { cwd, git, put, commit, base } = history(t);
  git('switch', '-qc', 'other');
  put('extra');
  const other = commit();
  git('switch', '-q', 'main');
  put('one');
  const red = commit();
  put('two');
  const cancelled = commit();
  put('three');
  const head = commit();
  const run = (head_sha, conclusion = 'success', event = 'push') => ({ head_sha, event, conclusion });
  const runs = [
    run(red, 'failure'),
    run(cancelled, 'cancelled'),
    run(other),
    run(head, 'success', 'pull_request'),
    run(base)
  ];
  assert.equal(selectBase(runs, cwd), base);
  assert.deepEqual(diff(base, { cwd, local: false }), ['one', 'three', 'two']);
  assert.equal(selectBase([run(head), ...runs], cwd), head);
  assert.equal(selectBase([], cwd), null);
  assert.equal(selectBase([run('0'.repeat(40)), run(other)], cwd), null);
});

test('учитываются обе стороны переименования, пробелы, незаписанный файл, индекс и рабочая правка', (t) => {
  const { cwd, git, put, base } = history(t);
  renameSync(join(cwd, 'component'), join(cwd, 'component.md'));
  git('add', '-A');
  put('staged');
  git('add', 'staged');
  put('new file');
  assert.deepEqual(diff(base, { cwd }), ['component', 'component.md', 'new file', 'staged']);
  assert.deepEqual(diff(base, { cwd, local: false }), []);
  put('component', 'different');
  assert.ok(diff(base, { cwd }).includes('component'));
});

test('сравнение видит изменения за пределами первых 300 файлов', (t) => {
  const { cwd, put, commit, base } = history(t);
  for (let i = 0; i < 301; i++) put(i + '.md');
  put('work.rs');
  commit();
  assert.equal(diff(base, { cwd, local: false }).at(-1), 'work.rs');
});

test('файл с правками в индексе остаётся в плане, даже если на диске восстановлена исходная версия', (t) => {
  const { cwd, git, put, base } = history(t);
  put('component', 'for commit');
  git('add', 'component');
  put('component', 'component');
  assert.deepEqual(diff(base, { cwd }), ['component']);
});

test('документации и точечному тесту не требуется установка инструментов интерфейса для расчёта', async () => {
  const { planningSteps } = await import('./changes.mjs');
  for (const paths of [
    [],
    ['docs/example.md'],
    ['AGENTS.md'],
    ['apps/ui/src/lib/clients/view.test.ts'],
    ['crates/mw-core/tests/clients.rs']
  ]) {
    assert.deepEqual(planningSteps(paths), { install: false, verify: false });
  }
  for (const paths of [
    null,
    ['scripts/ci/plan.mjs'],
    ['.github/workflows/ci.yml'],
    ['apps/ui/package-lock.json']
  ]) {
    assert.deepEqual(planningSteps(paths), { install: true, verify: true });
  }
  for (const file of ['src/lib/templates/SheetPage.svelte', 'src/lib/i18n/ru.ts', 'e2e/support/intake.ts']) {
    assert.deepEqual(planningSteps(['apps/ui/' + file]), { install: true, verify: false });
  }
});

test('более поздний неуспешный полный CI отменяет зачёт того же кода до следующего успеха', (t) => {
  const { base, cwd, put, commit } = history(t);
  const green = { head_sha: base, event: 'push', conclusion: 'success' };
  const red = { head_sha: base, event: 'workflow_dispatch', conclusion: 'failure' };
  assert.equal(selectBase([red, green], cwd), null);
  put('second');
  const head = commit();
  const failed = { ...red, head_sha: head };
  assert.equal(selectBase([{ ...failed, event: 'push' }, failed, green], cwd), null);
  assert.equal(selectBase([{ ...failed, event: 'push', conclusion: 'success' }, failed, green], cwd), head);
  assert.equal(selectBase([{ ...red, conclusion: 'success' }, red, green], cwd), base);
  assert.equal(selectBase([{ ...green, conclusion: 'cancelled' }, green], cwd), base);
});
