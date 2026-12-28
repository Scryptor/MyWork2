import { execFileSync } from 'node:child_process';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { root, inventory } from './ui.mjs';

const cwd = join(root, 'apps/ui');
const cli = ['node_modules/@playwright/test/cli.js', 'test'];
const env = {
  ...process.env,
  MW_E2E_PROJECT: undefined,
  MW_E2E_FILES: undefined,
  MW_DATABASE_URL: undefined,
  MW_DATA_DIR: undefined
};

export function npm(script, extra = {}) {
  const windows = process.platform === 'win32';
  execFileSync(windows ? 'cmd.exe' : 'npm', windows ? ['/c', 'npm', 'run', script] : ['run', script], {
    cwd,
    env: { ...env, ...extra },
    stdio: 'inherit'
  });
}

// Состав частей зависит от всего множества тестов и проектов. Делим только при запуске.
export function discoveryArgs(args) {
  return args.filter(
    (arg, index) => arg !== '--shard' && !arg.startsWith('--shard=') && args[index - 1] !== '--shard'
  );
}

// Фильтры файла, строки и названия разбирает сам Playwright. --list ничего не запускает.
export function discover(args) {
  const json = execFileSync(process.execPath, [...cli, ...discoveryArgs(args), '--list', '--reporter=json'], {
    cwd,
    // Список читаем из stdout. Именованный отчёт принадлежит основному прогону.
    env: {
      ...env,
      PLAYWRIGHT_JSON_OUTPUT_FILE: undefined,
      PLAYWRIGHT_JSON_OUTPUT_DIR: undefined,
      PLAYWRIGHT_JSON_OUTPUT_NAME: undefined
    },
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024
  });
  const { suites, errors } = JSON.parse(json);
  if (errors?.length || !suites.length) throw Error('Не удалось выбрать сценарии Playwright');
  const projects = new Set();
  function visit(suite) {
    for (const spec of suite.specs) for (const test of spec.tests) projects.add(test.projectName);
    for (const child of suite.suites ?? []) visit(child);
  }
  for (const suite of suites) visit(suite);
  return { files: suites.map((s) => s.file).sort(), projects: [...projects].sort() };
}

export function preparation(files) {
  if (!files.length) return [];
  const commands = [['build', '--locked', '-p', 'mw-server']];
  if (files.includes('import.spec.ts'))
    commands.push([
      'build',
      '--locked',
      '-p',
      'mw-legacy',
      '--features',
      'fixtures',
      '--example',
      'make_fixture'
    ]);
  return commands;
}

export function browserEnvironment(files, project, source = env) {
  const target = resolve(root, source.CARGO_TARGET_DIR || 'target');
  const bin = (name) => join(target, 'debug', name + (process.platform === 'win32' ? '.exe' : ''));
  return {
    ...source,
    MW_DATABASE_URL: undefined,
    MW_DATA_DIR: undefined,
    CARGO_TARGET_DIR: target,
    MW_E2E_LAYOUT_SCREENSHOTS: source.MW_E2E_LAYOUT_SCREENSHOTS ?? '0',
    MW_E2E_FILES: JSON.stringify(files),
    MW_E2E_PROJECT: project,
    MW_E2E_SERVER_BIN: bin('mw-server'),
    MW_E2E_FIXTURE_BIN: files.includes('import.spec.ts') ? bin('examples/make_fixture') : undefined
  };
}

export function runBrowser(files, args = [], project) {
  if (!files.length) return;
  const local = browserEnvironment(files, project);
  for (const command of preparation(files))
    execFileSync('cargo', command, { cwd: root, stdio: 'inherit', env: local });
  execFileSync(process.execPath, [...cli, ...args], { cwd, stdio: 'inherit', env: local });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  if (args.some((arg) => ['--list', '--help', '-h', '--version'].includes(arg))) {
    execFileSync(process.execPath, [...cli, ...args], { cwd, stdio: 'inherit', env });
  } else {
    const { files, projects } = args.length ? discover(args) : { files: inventory().specs, projects: [] };
    npm('build');
    runBrowser(files, args, projects.length === 1 ? projects[0] : undefined);
  }
}
