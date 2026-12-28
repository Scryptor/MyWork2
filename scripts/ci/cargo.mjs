import { existsSync } from 'node:fs';
import { root } from './ui.mjs';

export function integrationTarget(path) {
  const match = /^(crates\/[^/]+\/tests\/)([a-zA-Z0-9_]+)(\.rs|\/.*\.rs)$/.exec(path);
  if (!match || !existsSync(root + path)) return;
  const [, dir, name, tail] = match;
  if (['common', 'fixtures'].includes(name)) return;
  if (tail === '.rs' || existsSync(root + dir + name + '/main.rs')) return name;
}

// Сравниваем все поля, кроме собственного номера программы. Изменение SDK,
// зависимости, схемы, скрипта или номера диагностики требует обычного плана.
export function ownVersion(path, before, after) {
  if (
    !before ||
    !/^(?:Cargo\.(?:toml|lock)|apps\/(?:desktop|ui)\/package(?:-lock)?\.json|apps\/desktop\/src-tauri\/(?:Cargo\.(?:toml|lock)|tauri\.conf\.json)|crates\/mw-api\/openapi\.json)$/.test(
      path
    )
  )
    return false;
  const original = before(path);
  if (!original) return false;
  let updated;
  try {
    updated = after(path);
  } catch {
    return false;
  }
  if (updated === original) return false;
  function normalized(text) {
    if (path.endsWith('Cargo.lock'))
      return text.replace(
        /^(\[\[package\]\]\r?\nname = "mw-(?:api|core|db|docs|domain|legacy|server|desktop)"\r?\nversion = ")\d+\.\d+\.\d+(?:-[\w.-]+)?"/gm,
        '$1"'
      );
    if (path.endsWith('Cargo.toml'))
      return text.replace(
        /^(\[(?:workspace\.package|package)\]\r?\n(?:name = "mw-desktop"\r?\n)?version = ")\d+\.\d+\.\d+(?:-[\w.-]+)?"/m,
        '$1"'
      );
    const value = JSON.parse(text);
    const entries = [path.endsWith('openapi.json') ? value.info : value];
    if (path.endsWith('package-lock.json')) entries.push(value.packages['']);
    for (const obj of entries) {
      if (typeof obj.version === 'string' && /^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(obj.version))
        obj.version = '';
    }
    return JSON.stringify(value);
  }
  try {
    if (
      path.endsWith('.json') &&
      JSON.stringify(JSON.parse(original)) === JSON.stringify(JSON.parse(updated))
    )
      return false;
    return normalized(original) === normalized(updated);
  } catch {
    return false;
  }
}
