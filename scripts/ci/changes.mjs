import { execFileSync } from 'node:child_process';
import { root } from './ui.mjs';

function git(cwd, ...args) {
  return execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 32 * 1024 * 1024, stdio: 'pipe' });
}

// Берём только завершённые push или принудительно полные проверки, достижимые из HEAD.
// Сравнение с github.event.before потеряло бы отменённый или не прошедший прогон.
export function selectBase(runs, cwd = root) {
  const byCommit = new Map();
  for (const run of runs) {
    if (!['push', 'workflow_dispatch'].includes(run.event)) continue;
    if (['cancelled', 'skipped'].includes(run.conclusion)) continue;
    if (!byCommit.has(run.head_sha)) byCommit.set(run.head_sha, []);
    byCommit.get(run.head_sha).push(run);
  }
  const commits = git(cwd, 'rev-list', '--topo-order', '--max-count=128', 'HEAD').split('\n');
  for (const sha of commits) {
    const results = byCommit.get(sha) ?? [];
    if (results[0]?.conclusion === 'success') return sha;
    // Нельзя потерять ошибку полного запуска за несколькими неудачными push.
    for (const run of results) {
      if (run.conclusion === 'success') break;
      if (run.event === 'workflow_dispatch') return null;
    }
  }
  return null;
}

export function githubBase() {
  const { GITHUB_EVENT_NAME, GITHUB_REPOSITORY } = process.env;
  if (GITHUB_EVENT_NAME === 'workflow_dispatch') return null;
  const runs = execFileSync(
    'gh',
    [
      'api',
      'repos/' + GITHUB_REPOSITORY + '/actions/workflows/ci.yml/runs?status=completed&per_page=100',
      '--jq',
      '.workflow_runs | sort_by(.updated_at,.id) | reverse | map({id,head_sha,event,conclusion})'
    ],
    { encoding: 'utf8' }
  );
  const results = JSON.parse(runs);
  const sha = selectBase(results);
  return results.find(
    (run) =>
      run.head_sha === sha &&
      run.conclusion === 'success' &&
      ['push', 'workflow_dispatch'].includes(run.event)
  );
}

export function resolveBase(ref) {
  return git(root, 'rev-parse', '--verify', '--end-of-options', ref + '^{commit}').trim();
}

export function diff(base, { cwd = root, local = true } = {}) {
  const files = git(cwd, 'diff', '--no-renames', '--name-only', '-z', base, ...(local ? [] : ['HEAD']), '--');
  const extra = local
    ? git(cwd, 'diff', '--cached', '--no-renames', '--name-only', '-z', base, '--') +
      git(cwd, 'ls-files', '-z', '--others', '--exclude-standard')
    : '';
  return [...new Set((files + extra).split('\0').filter(Boolean))].sort();
}

export function previous(base, file) {
  try {
    return git(root, 'show', base + ':' + file);
  } catch {
    return undefined;
  }
}

export function partial(cwd = root) {
  const changed = (...args) =>
    git(cwd, 'diff', '--name-only', '--no-renames', '-z', ...args, '--')
      .split('\0')
      .filter(Boolean);
  const staged = new Set(changed('--cached'));
  return new Set(changed().filter((file) => staged.has(file)));
}

export function planningSteps(files) {
  const verify =
    !files ||
    files.some(
      (file) =>
        file.startsWith('scripts/ci/') ||
        file === '.github/workflows/ci.yml' ||
        /^apps\/ui\/package(?:-lock)?\.json$/.test(file)
    );
  const install =
    verify ||
    files.some((file) => /^apps\/ui\/(?:src|e2e)\//.test(file) && !/\.(?:test|spec)\.ts$/.test(file));
  return { install, verify };
}
