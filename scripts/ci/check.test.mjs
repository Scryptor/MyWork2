import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { root, inventory } from './ui.mjs';

test('ручной CI отдаёт обеим матрицам весь фактический список Playwright и полный Vitest', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'mw-matrix-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const env = {
    ...process.env,
    GITHUB_EVENT_NAME: 'workflow_dispatch',
    GITHUB_OUTPUT: join(folder, 'output'),
    GITHUB_STEP_SUMMARY: join(folder, 'summary')
  };
  const run = (...args) => execFileSync(process.execPath, args, { cwd: root, env, encoding: 'utf8' });
  run('scripts/ci/base.mjs');
  const outputs = () =>
    Object.fromEntries(
      readFileSync(env.GITHUB_OUTPUT, 'utf8')
        .trim()
        .split('\n')
        .map((line) => {
          const at = line.indexOf('=');
          return [line.slice(0, at), line.slice(at + 1)];
        })
    );
  assert.deepEqual(outputs(), { base: '', install: 'true', verify: 'true' });
  env.MW_CI_BASE = outputs().base;
  run('scripts/ci/check.mjs', '--ci');
  const plan = JSON.parse(outputs().plan);
  assert.equal(plan.unit, null);
  assert.deepEqual(
    plan.groups.map((g) => g.number),
    [1, 2, 3, 4]
  );
  assert.deepEqual(plan.groups.flatMap((group) => JSON.parse(group.files)).sort(), inventory().specs);
});
