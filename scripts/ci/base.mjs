import { appendFileSync } from 'node:fs';
import { diff, githubBase, planningSteps } from './changes.mjs';

// Только этот шаг имеет токен Actions. При недоступном API продолжаем полным планом.
let base = null;
let files = null;
try {
  const source = githubBase();
  if (source) {
    base = source.head_sha;
    files = diff(base, { local: false });
    if (process.env.GITHUB_STEP_SUMMARY) {
      const url =
        (process.env.GITHUB_SERVER_URL ?? 'https://github.com') +
        '/' +
        process.env.GITHUB_REPOSITORY +
        '/actions/runs/' +
        source.id;
      appendFileSync(
        process.env.GITHUB_STEP_SUMMARY,
        'Сравниваем с [успешным запуском CI](' + url + ') для ' + base + '\n'
      );
    }
  }
} catch {
  console.warn('Не удалось сверить код с прошедшим CI. Выполняем весь набор.');
  base = null;
}
const { install, verify } = planningSteps(files);
appendFileSync(
  process.env.GITHUB_OUTPUT,
  'base=' + (base ?? '') + '\ninstall=' + install + '\nverify=' + verify + '\n'
);
