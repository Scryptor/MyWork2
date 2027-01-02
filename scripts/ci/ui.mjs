import { readFileSync, readdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { posix } from 'node:path';
import { fileURLToPath } from 'node:url';

export const root = fileURLToPath(new URL('../../', import.meta.url));
const fromUI = createRequire(root + 'apps/ui/package.json');
const ui = 'apps/ui/';

export function specFiles(files) {
  const candidates = files.filter((f) => /^e2e\/.*\.(?:test|spec)\.[cm]?[jt]sx?$/i.test(f));
  const unknown = candidates.find((f) => !/^e2e\/[a-z0-9-]+\.spec\.ts$/.test(f));
  if (unknown) throw Error('Файл Playwright вне известной схемы имён: ' + unknown);
  return candidates.map((f) => f.slice(4));
}

export function inventory() {
  const read = (file) => readFileSync(root + file, 'utf8');
  const files = ['e2e', 'scripts', 'src']
    .flatMap((dir) =>
      readdirSync(root + ui + dir, { recursive: true, withFileTypes: true })
        .filter((file) => file.isFile())
        .map((file) =>
          (file.parentPath.replaceAll('\\', '/') + '/' + file.name).slice(
            (root + ui).replaceAll('\\', '/').length
          )
        )
    )
    .sort();
  const specs = specFiles(files);
  if (!specs.length) throw new Error('Не найдены файлы Playwright');
  let index;
  return {
    read,
    specs,
    files,
    affected: (paths, boundary = () => false) => {
      index ??= consumers(files, read);
      const affected = new Set(paths);
      for (const path of affected) {
        if (!boundary(path)) for (const file of index.get(path) ?? []) affected.add(file);
      }
      return [...affected];
    }
  };
}

// Граф ссылок нужен для тестовых обёрток, общих функций и конечных страниц.
// Включаем также импорты типов. Код приложения и импорты из него не выполняем.
function consumers(files, read) {
  const ts = fromUI('typescript');
  const graph = new Map();
  const paths = new Set(files);
  for (const file of files.filter((path) => /\.(?:[mc]?[jt]s|svelte)$/.test(path))) {
    const input = read(ui + file);
    const code = file.endsWith('.svelte')
      ? [...input.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script\s*>/g)].map((match) => match[1]).join('\n')
      : input;
    const names = ts.preProcessFile(code, true, true).importedFiles.map((entry) => entry.fileName);
    // Компонент можно подгружать из атрибута в разметке Svelte, вне <script>.
    if (file.endsWith('.svelte')) {
      for (const match of input.matchAll(/\bimport\s*\(\s*['"]([^'"]+)['"]/g)) names.push(match[1]);
    }
    for (const specifier of names) {
      const spec = specifier.split('?')[0];
      let path;
      if (spec.startsWith('#lib/')) path = 'src/lib/' + spec.slice(5);
      else if (spec.startsWith('.')) path = posix.join(posix.dirname(file), spec);
      else continue;
      const resolved = [path, path.replace(/\.js$/, '.ts'), path + '.ts', path + '/index.ts'].find((name) =>
        paths.has(name)
      );
      if (!resolved) continue;
      if (!graph.has(resolved)) graph.set(resolved, new Set());
      graph.get(resolved).add(file);
    }
  }
  return graph;
}

// Адрес открывается не всегда напрямую. Учитываем и переходы из соседних разделов.
// Новые страницы без правила требуют всего набора, пока не проверены связи.
const routes = {
  labels: 'labels navigation settings-readonly',
  'templates/[kind]':
    'template-* login settings-documents settings-logo settings-readonly layout-editor stock-map',
  cash: 'cash warranty-refund stock-operations import',
  assignments: 'assignments',
  reports: 'reports master-rates order-handoffs order-payments stock-operations import navigation',
  stock:
    'labels stock-* stock order-parts order-panel order-card order-delete settings-dictionaries navigation help-everywhere mobile-scan network-intake reports import',
  clients:
    'context-menus clients clients-merge devices exports mobile-workshop help-everywhere layout settings-roles intake print phone-countries order-columns sidebar reports',
  'orders/[id]':
    'labels checklist-dialogs checklist-map checklists device-conflicts devices diagnostics help-everywhere imei import intake layout login mobile-photos mobile-workshop network-intake order-* orders partner-order print settings-documents settings-statuses settings settings-roles stock-compatibility typical-work warranty-* clients',
  orders:
    'context-menus labels orders order-* ordering issue-required bulk bulk-print reports clients clients-merge devices device-conflicts intake imei partner-order print typical-work warranty-* diagnostics checklists checklist-* settings-* mobile-* network-* exports fields navigation layout help-* login sidebar stock* assignments smoke app cash',
  settings:
    'settings settings-* login updates layout layout-settings help-* network-* diagnostic-network backups phone-countries mobile-* master-rates checklist* import template-editor print',
  'settings/general':
    'checklist-dialogs diagnostic-network help-everywhere layout-settings master-rates network-wizard phone-countries settings-documents settings-readonly settings-roles settings updates',
  'settings/appearance': 'help-everywhere layout layout-settings settings theme',
  'settings/orders':
    'help-everywhere help-hints issue-required layout layout-settings partner-order settings-readonly settings sidebar',
  'settings/points': 'help-everywhere layout-settings settings-readonly settings-statuses settings',
  'settings/context-menus': 'context-menus settings settings-readonly layout-settings',
  'settings/shortcuts': 'settings',
  'settings/import/[id]': 'import settings help-everywhere layout-settings',
  'settings/import/latest': 'import settings help-everywhere layout-settings',
  'settings/documents':
    'settings-documents settings-logo settings-readonly template-editor settings login layout-settings print',
  'settings/print': 'labels settings-documents settings-readonly layout-settings print',
  'settings/about': 'updates settings settings-readonly layout-settings help-everywhere order-card',
  'settings/backups': 'backups settings settings-readonly',
  'settings/import': 'import settings help-everywhere layout-settings',
  'settings/network': 'network-* diagnostic-network settings settings-readonly mobile-*',
  'settings/checklists': 'checklist* settings settings-readonly help-everywhere',
  'settings/dictionaries':
    'settings-dictionaries settings settings-readonly help-everywhere layout-settings cash',
  'settings/roles': 'settings-roles settings-readonly settings layout-settings',
  'settings/users': 'settings-users settings-roles settings-readonly settings master-rates layout-settings',
  'settings/statuses': 'settings-statuses settings-readonly settings help-everywhere layout-settings',
  design: 'smoke basics fields media layers table navigation ordering theme',
  setup: 'setup import layout help-everywhere login',
  capture: 'mobile-* order-photos',
  pair: 'mobile-* login'
};

export function flows(repo, rule) {
  const matching = new Set();
  for (const pattern of rule.split(' ')) {
    const files = repo.specs.filter((file) =>
      pattern.endsWith('*') ? file.startsWith(pattern.slice(0, -1)) : file === pattern + '.spec.ts'
    );
    // После удаления или переименования старое правило больше не гарантирует полноту.
    if (!files.length) return repo.specs;
    for (const file of files) matching.add(file);
  }
  return [...matching].sort();
}

// Эти компоненты подключены в общую оболочку, но открываются только по действию.
// Ограничение касается Playwright. Для Vitest учитываем всех потребителей.
const dialogs = {
  'src/lib/ui/ContextMenu.svelte':
    `${routes.design} assignments cash context-menus labels reports settings-dictionaries sidebar stock stock-map`,
  'src/lib/labels/ThermalDialog.svelte': 'labels print bulk-print stock-map',
  'src/lib/intake/IntakeSheet.svelte':
    'labels checklist-dialogs checklist-map checklists clients device-conflicts devices help-everywhere help-hints imei intake layout mobile-photos mobile-workshop network-intake order-card order-dates order-handoffs order-master orders partner-order phone-countries print settings-dictionaries settings-readonly settings-roles settings stock-compatibility stock theme warranty-complaint',
  'src/lib/app/AppTopBar.svelte':
    'app diagnostics bulk-print login mobile-login mobile-scan mobile-workshop intake settings-roles settings layout layout-settings layout-editor theme scale sidebar navigation',
  'src/lib/orders/OrderPanel.svelte':
    'context-menus labels app cash clients diagnostics help-everywhere import intake issue-required layout mobile-scan mobile-workshop order-* orders partner-order print reports settings stock-compatibility template-input typical-work warranty-complaint',
  'src/lib/stock/StockPickDialog.svelte': 'context-menus order-parts stock-compatibility',
  'src/lib/orders/OrderComments.svelte':
    'context-menus mobile-workshop login network-intake order-comments order-panel order-card layout'
};

export function browserPages(repo, path) {
  const isDialog = (f) => Object.hasOwn(dialogs, f);
  return repo.affected([path], isDialog).filter((f) => isDialog(f) || /^src\/routes\/.*\+[\w-]+\./.test(f));
}

export function pageTests(repo, path) {
  if (Object.hasOwn(dialogs, path)) return flows(repo, dialogs[path]);
  const key = path.replace(/^src\/routes\/(?:\(app\)\/)?/, '').split('/+')[0];
  if (!Object.hasOwn(routes, key)) return repo.specs;
  const matching = new Set(flows(repo, routes[key]));
  const address = '/' + key.replace(/\[\w+\]$/, '');
  for (const file of repo.specs) {
    const code = repo
      .read(ui + 'e2e/' + file)
      .replaceAll('\\/', '/')
      .replaceAll('/api/v1/', '');
    if (code.includes(address)) matching.add(file);
  }
  return matching;
}

// Сравниваем весь исходник за вычетом разрешённых значений, включая код вне ru.
// Вне редактора сужаем только замены строк в уже существующих полях словаря.
function dictionary(ts, text) {
  const file = ts.createSourceFile('ru.ts', text, ts.ScriptTarget.Latest, true);
  if (file.parseDiagnostics.length) return;
  const declaration = file.statements
    .filter(ts.isVariableStatement)
    .flatMap((s) => [...s.declarationList.declarations])
    .find((d) => d.name.getText() === 'ru');
  let obj = declaration?.initializer;
  if (obj && ts.isAsExpression(obj)) obj = obj.expression;
  if (!obj || !ts.isObjectLiteralExpression(obj)) return;
  const regions = [];
  const defaults = [];
  function scan(object, path) {
    for (const entry of object.properties) {
      if (!ts.isPropertyAssignment(entry) || !ts.isIdentifier(entry.name)) continue;
      const field = entry.name.text;
      const value = entry.initializer;
      const key = path[0] ?? field;
      if (key === 'templates' && !path.length) regions.push({ key, value });
      if (ts.isObjectLiteralExpression(value)) scan(value, [...path, field]);
      if (!ts.isStringLiteral(value)) continue;
      if (key !== 'templates')
        regions.push({ key, value, field: path.length ? (path[1] ?? field) : undefined });
      if (
        path.join('.') === 'templates.defaults' &&
        ['text', 'fieldLabel', 'signatureLeft', 'signatureRight'].includes(field) &&
        value.text.trim() &&
        /^[^{}\r\n]{1,200}$/u.test(value.text)
      )
        defaults.push({ key, value });
    }
  }
  scan(obj, []);
  function masked(entries) {
    const parts = [];
    let offset = 0;
    for (const { value } of entries) {
      parts.push(text.slice(offset, value.getStart()));
      offset = value.end;
    }
    return parts.join('\0') + '\0' + text.slice(offset);
  }
  return { defaults: masked(defaults), sections: masked(regions), regions };
}

// Учитываем прямые обращения и обычную краткую запись const t = ru.print.
// При передаче раздела целиком или выборе по переменной оставляем его потребителя.
function readsField(body, key, fields) {
  if (!/^[A-Za-z_]\w*$/.test(key)) return true;
  const section = '\\bru\\s*\\.\\s*' + key + '\\b';
  const names = [section];
  const binding = new RegExp('\\bconst\\s+([A-Za-z_]\\w*)\\s*=\\s*' + section + '\\s*;', 'g');
  const remainder = body.replace(binding, (_, name) => {
    names.push('\\b' + name + '\\b');
    return '';
  });
  const references = new RegExp('(?:' + names.join('|') + ')(?:\\s*\\.\\s*(\\w+))?', 'g');
  for (const [, field] of remainder.matchAll(references)) {
    if (!field || fields.has(undefined) || fields.has(field)) return true;
  }
  return false;
}

export function dictionaryChange(repo, before, after) {
  if (!before || !after || before === after) return;
  const ts = fromUI('typescript');
  const old = dictionary(ts, before);
  const next = dictionary(ts, after);
  if (!old || !next) return;
  if (old.defaults === next.defaults) return { defaults: true, readers: [] };
  if (old.sections !== next.sections || old.regions.length !== next.regions.length) return;
  const keys = new Map();
  for (const [i, { key, value, field }] of next.regions.entries()) {
    if (value.getText() === old.regions[i].value.getText()) continue;
    if (!keys.has(key)) keys.set(key, new Set());
    keys.get(key).add(field);
  }
  const missing = new Set(keys.keys());
  const readers = [];
  const locale = 'src/lib/i18n/ru.ts';
  for (const file of repo.affected([locale], (f) => f !== locale)) {
    if (file === locale) continue;
    const code = repo.read(ui + file);
    // Для переименованного импорта, передачи всего словаря или динамического ключа
    // одного поиска по имени поля недостаточно. В этом случае нужен весь интерфейс.
    const binding = "import { ru } from '#lib/i18n/ru.js';";
    if (!code.includes(binding)) return;
    const body = code.replace(binding, '').replace(/['"]ru['"]|ru-RU|\.ru\//g, '');
    if (/\bru\b(?!\s*\.\s*\w+)/.test(body)) return;
    for (const [key, fields] of keys) {
      if (!readsField(body, key, fields)) continue;
      readers.push(file);
      missing.delete(key);
    }
  }
  if (!keys.size || missing.size) return;
  return { defaults: false, readers: [...new Set(readers)], templates: keys.has('templates') };
}
