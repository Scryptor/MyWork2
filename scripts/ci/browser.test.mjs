import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { inventory, root, specFiles } from './ui.mjs';
import { discover, preparation } from './browser.mjs';

test('обнаружение Playwright совпадает с планом, фильтр движка и файла не требует запуска серверов', () => {
  const all = discover([]);
  assert.deepEqual(all.files, inventory().specs);
  assert.deepEqual(all.projects, ['chromium', 'webkit']);
  assert.deepEqual(discover(['e2e/cash.spec.ts', '--project=webkit']), {
    files: ['cash.spec.ts'],
    projects: ['webkit']
  });
});

test('неопознанный тест нельзя молча потерять при отправке файлов в CI', () => {
  const known = ['e2e/support/api.ts', 'e2e/smoke.spec.ts', 'src/view.test.ts'];
  assert.deepEqual(specFiles(known), ['smoke.spec.ts']);
  for (const file of ['e2e/group/new.spec.ts', 'e2e/feature.test.js', 'e2e/view.spec.mts'])
    assert.throws(() => specFiles([...known, file]), /Playwright/);
});

test('локальная подготовка собирает сервер один раз и генератор только для импорта', () => {
  for (const files of [
    ['settings.spec.ts', 'cash.spec.ts'],
    ['import.spec.ts', 'setup.spec.ts']
  ]) {
    const setup = preparation(files);
    assert.deepEqual(setup[0], ['build', '--locked', '-p', 'mw-server']);
    if (files.includes('import.spec.ts')) {
      assert.deepEqual(setup[1], [
        'build',
        '--locked',
        '-p',
        'mw-legacy',
        '--features',
        'fixtures',
        '--example',
        'make_fixture'
      ]);
    } else assert.equal(setup.length, 1);
  }
  assert.deepEqual(preparation([]), []);
});

test('пустой план Vitest допустим, испорченная выборка завершает задание с ошибкой', () => {
  function launch(value) {
    return spawnSync(process.execPath, ['../../scripts/ci/unit.mjs'], {
      cwd: root + 'apps/ui',
      encoding: 'utf8',
      env: { ...process.env, MW_UNIT_FILES: JSON.stringify(value) }
    });
  }
  assert.equal(launch([]).status, 0);
  for (const entry of [{}, false, ['src/missing.test.ts'], ['src/../package.json']])
    assert.notEqual(launch(entry).status, 0);
});

test('линтер получает существующие файлы с круглыми и квадратными скобками без подстановки оболочки', async () => {
  const { lintCommands } = await import('./lint.mjs');
  const page = 'src/routes/(app)/templates/[kind]/+page.svelte';
  const files = [page, 'src/app.html', 'package.json'];
  assert.deepEqual(
    lintCommands(files).map((args) => args.slice(1)),
    [['--check', ...files], [page]]
  );
  assert.deepEqual(lintCommands([]), []);
  assert.deepEqual(
    lintCommands(null).map((args) => args.slice(1)),
    [['--check', '.'], ['.']]
  );
  for (const entry of [{}, ['--help'], ['../desktop/package.json'], ['src/not-here.ts']])
    assert.throws(() => lintCommands(entry));
});

test('местный запуск изолирует рабочую базу и делает полную съёмку только по запросу', async () => {
  const { browserEnvironment } = await import('./browser.mjs');
  const contaminated = {
    MW_DATABASE_URL: 'do-not-use',
    MW_DATA_DIR: 'example',
    MW_E2E_FIXTURE_BIN: 'old',
    MW_E2E_PROJECT: 'webkit'
  };
  const env = browserEnvironment(['cash.spec.ts'], undefined, contaminated);
  assert.equal(env.MW_E2E_LAYOUT_SCREENSHOTS, '0');
  assert.equal(env.MW_DATABASE_URL, undefined);
  assert.equal(env.MW_DATA_DIR, undefined);
  assert.equal(env.MW_E2E_PROJECT, undefined);
  assert.equal(env.MW_E2E_FIXTURE_BIN, undefined);
  assert.deepEqual(JSON.parse(env.MW_E2E_FILES), ['cash.spec.ts']);
  const full = browserEnvironment(['import.spec.ts', 'layout.spec.ts'], 'chromium', {
    MW_E2E_LAYOUT_SCREENSHOTS: '1'
  });
  assert.equal(full.MW_E2E_LAYOUT_SCREENSHOTS, '1');
  assert.equal(full.MW_E2E_PROJECT, 'chromium');
  assert.match(full.MW_E2E_FIXTURE_BIN, /make_fixture(?:\.exe)?$/);
});

test('ручное деление Playwright на части применяется один раз, включая форму с отдельным аргументом', async () => {
  const { discoveryArgs } = await import('./browser.mjs');
  for (const arg of [['--shard=1/2'], ['--shard', '1/2']]) {
    const args = ['--project=webkit', ...arg, '--workers=2'];
    assert.deepEqual(discoveryArgs(args), ['--project=webkit', '--workers=2']);
  }
});

test('построение списка не пишет поверх итогового отчёта Playwright', async (t) => {
  const { mkdtempSync, rmSync, existsSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { join } = await import('node:path');
  const dir = mkdtempSync(join(tmpdir(), 'mw-report-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const report = join(dir, 'result.json');
  const run = spawnSync(
    process.execPath,
    [
      '--input-type=module',
      '-e',
      "import {discover} from './scripts/ci/browser.mjs'; console.log(JSON.stringify(discover(['e2e/cash.spec.ts','--reporter=json'])));"
    ],
    { cwd: root, encoding: 'utf8', env: { ...process.env, PLAYWRIGHT_JSON_OUTPUT_FILE: report } }
  );
  assert.equal(run.status, 0, run.stderr);
  assert.deepEqual(JSON.parse(run.stdout).files, ['cash.spec.ts']);
  assert.equal(existsSync(report), false);
});
