import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';

const files = JSON.parse(process.env.MW_UNIT_FILES);
if (files !== null && !Array.isArray(files)) throw new Error('Неверный план Vitest');
if (files === null || files.length) {
  for (const file of files ?? []) {
    if (
      typeof file !== 'string' ||
      file.includes('..') ||
      !/^(src|scripts)\/.*\.test\.ts$/.test(file) ||
      !existsSync(file)
    )
      throw new Error('Файл Vitest не найден: ' + file);
  }
  execFileSync(process.execPath, ['node_modules/vitest/vitest.mjs', 'run', ...(files ?? [])], {
    stdio: 'inherit'
  });
} else {
  console.log('Нет изменений, затрагивающих Vitest.');
}
