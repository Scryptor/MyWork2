import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { root } from './ui.mjs';

// Изменение самого линтера, его настроек или зависимостей проверяем на всём проекте.
export function lintFiles(repo, changes) {
  if (!changes) return null;
  const selected = [];
  for (const path of changes) {
    if (!path.startsWith('apps/ui/')) continue;
    const file = path.slice(8);
    if (file.startsWith('static/')) continue;
    if (!repo.files.includes(file) && !['package.json', 'playwright.config.ts'].includes(file)) return null;
    if (!/\.(?:[cm]?[jt]s|svelte|html|css|json|md)$/.test(file)) return null;
    selected.push(file);
  }
  return selected.length > 100 ? null : selected.sort();
}

export function lintCommands(files) {
  if (files !== null && !Array.isArray(files)) throw Error('Неверный список для линтера');
  for (const file of files ?? []) {
    if (
      typeof file !== 'string' ||
      !/^(src\/|scripts\/|e2e\/|package\.json$|playwright\.config\.ts$)/.test(file) ||
      file.includes('..') ||
      file.includes('\\') ||
      !existsSync(root + 'apps/ui/' + file)
    )
      throw Error('Неизвестный файл проверки стиля: ' + file);
  }
  if (!files?.length && files !== null) return [];
  const code = files?.filter((file) => /\.(?:[cm]?[jt]s|svelte)$/.test(file)) ?? ['.'];
  const steps = [['node_modules/prettier/bin/prettier.cjs', '--check', ...(files ?? ['.'])]];
  if (code.length) steps.push(['node_modules/eslint/bin/eslint.js', ...code]);
  return steps;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const step of lintCommands(JSON.parse(process.env.MW_LINT_FILES ?? 'null')))
    execFileSync(process.execPath, step, { cwd: root + 'apps/ui', stdio: 'inherit' });
}
