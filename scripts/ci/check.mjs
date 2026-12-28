import { execFileSync } from 'node:child_process';
import { appendFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { diff, partial, previous, resolveBase } from './changes.mjs';
import { makePlan, batches } from './plan.mjs';
import { npm, runBrowser } from './browser.mjs';
import { inventory, root } from './ui.mjs';

const { values } = parseArgs({
  options: {
    base: { type: 'string' },
    full: { type: 'boolean' },
    ci: { type: 'boolean' },
    'run-ui': { type: 'boolean' },
    json: { type: 'boolean' }
  }
});
const repo = inventory();
const base = values.full
  ? null
  : values.ci
    ? process.env.MW_CI_BASE || null
    : resolveBase(values.base ?? 'HEAD');
const changes = base ? diff(base, { local: !values.ci }) : null;
const split = values.ci ? new Set() : partial();
if (split.size)
  console.warn(
    'Индекс и рабочая копия различаются. Выполнение проверяет файлы на диске. Отдельно проверьте состав частичного коммита:',
    [...split]
  );
const plan = makePlan(repo, changes, {
  before: (path) => (split.has(path) ? undefined : previous(base, path))
});
const groups = batches(plan.browsers).map((files, index) => ({ number: index + 1, files }));
const result = { ...plan, groups, base };
const tasks = [
  plan.rust && 'Rust ' + (plan.rustArgs || 'целиком'),
  plan.measureClients && 'замер фильтра клиентов',
  plan.ui && 'проверки интерфейса',
  plan.build && 'сборка интерфейса',
  plan.e2e && 'сквозные сценарии',
  plan.fixture && 'данные импорта',
  plan.desktop && 'Tauri',
  plan.tools && 'упаковка и версии',
  plan.tac && 'справочник моделей',
  plan.deploy && 'развёртывание'
].filter(Boolean);
const lines = [
  base
    ? 'Сравнение с ' + base + ', изменено файлов ' + changes.length
    : 'Полная проверка без зачёта предыдущих результатов',
  tasks.length ? 'Выбраны ' + tasks.join(', ') : 'Для этих изменений сборка и тесты приложения не требуются',
  'Vitest — ' + (plan.unit === null ? 'все файлы' : plan.unit.length),
  'Playwright — ' + plan.browsers.length + ' из ' + repo.specs.length + ' файлов на каждый движок',
  ...groups.map((group) => 'Группа ' + group.number + ' — ' + group.files.join(', '))
];
if (values.ci) {
  appendFileSync(
    process.env.GITHUB_OUTPUT,
    'plan=' +
      JSON.stringify({
        ...result,
        groups: groups.map(({ number, files }) => ({ number, files: JSON.stringify(files) }))
      }) +
      '\n'
  );
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, lines.join('\n\n') + '\n');
}
console.log(values.json ? JSON.stringify(result) : lines.join('\n'));

// Та же выборка используется в GitHub. Имена файлов передаются отдельными аргументами
// или через JSON, без интерполяции путей в команды оболочки.
if (values['run-ui']) {
  if (plan.ui) {
    npm('verify:static', { MW_LINT_FILES: JSON.stringify(plan.lint) });
    execFileSync(process.execPath, ['../../scripts/ci/unit.mjs'], {
      cwd: root + 'apps/ui',
      stdio: 'inherit',
      env: { ...process.env, MW_UNIT_FILES: JSON.stringify(plan.unit) }
    });
  }
  if (plan.build) npm('build');
  runBrowser(plan.browsers);
}
