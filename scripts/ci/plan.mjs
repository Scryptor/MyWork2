import { lintFiles } from './lint.mjs';
import { integrationTarget, ownVersion } from './cargo.mjs';
import { dictionaryChange, browserPages, flows, pageTests } from './ui.mjs';

// Специализированные обработчики. Для остальных серверных правок проверяем весь интерфейс.
const scopedServerFlows = [
  [
    /^crates\/mw-(?:thermal\/|api\/src\/routes\/labels\.rs|core\/src\/(?:labels\/|attachments\/labels\.rs)|domain\/src\/labels\.rs)/,
    'labels print bulk-print stock-map intake settings-readonly'
  ],
  [/^crates\/mw-api\/src\/routes\/exports\.rs$/, 'exports'],
  [/^crates\/mw-core\/src\/export\//, 'exports cash reports stock-operations'],
  [/^crates\/mw-api\/src\/routes\/backups\.rs$/, 'backups settings settings-readonly updates'],
  [/^crates\/mw-core\/src\/backups\/settings\.rs$/, 'backups settings settings-readonly updates import'],
  [
    /^crates\/mw-(?:api\/src\/routes\/legacy_import\.rs|core\/src\/import\/|legacy\/src\/)/,
    'import layout-settings backups settings setup'
  ],
  [/^crates\/mw-core\/src\/tac\//, 'imei intake devices partner-order order-card help-everywhere'],
  [
    /^crates\/mw-core\/src\/master_rates\.rs$/,
    'master-rates reports order-* orders cash warranty-* settings settings-users settings-readonly bulk print clients import intake'
  ],
  [/^crates\/mw-api\/src\/routes\/assignments\.rs$/, 'assignments'],
  [/^crates\/mw-api\/src\/routes\/diagnostics\.rs$/, 'diagnostic* layout-settings settings settings-readonly']
];

// null — весь Vitest. Пустой список означает, что этап не нужен.
export function makePlan(repo, changes, { before, after = repo.read } = {}) {
  const p = { tac: false, ui: false, build: false, desktop: false, tools: false, rust: false, deploy: false };
  const browsers = new Set();
  const unit = new Set();
  const paths = [];
  const targets = new Set();
  let fullRust = false;
  let fullLint = false;
  let versionOnlyLock = false;
  const rust = (target) => {
    p.rust = true;
    if (target) targets.add(target);
    else fullRust = true;
  };
  let allUnits = false;
  const add = (files) => {
    for (const f of files) browsers.add(f);
  };
  const fullUI = () => {
    p.ui = p.build = allUnits = true;
    add(repo.specs);
  };
  const full = () => {
    fullLint = true;
    fullUI();
    rust();
    p.tac = p.desktop = p.tools = p.deploy = true;
  };

  if (!changes) full();
  for (const path of changes ?? []) {
    if (path === 'docs/server-deploy.md') {
      p.tools = true;
      continue;
    }
    if (/^docs\/releases\/[0-9].*\.md$/.test(path)) {
      p.desktop = p.tools = true;
      continue;
    }
    if (path.startsWith('docs/') || path.endsWith('.md')) continue;
    if (/^output\/imagegen\/.*\.(png|jpe?g|webp)$/i.test(path) || /^scripts\/ci\/.*\.test\.mjs$/.test(path))
      continue;
    if (path === 'LICENSE') {
      p.tools = true;
      continue;
    }
    if (path === 'clippy.toml') {
      rust();
      p.desktop = true;
      continue;
    }
    if (ownVersion(path, before, after)) {
      if (path === 'apps/ui/package.json') p.ui = true;
      if (path === 'apps/ui/package-lock.json') versionOnlyLock = true;
      p.tools = p.build = p.desktop = true;
      rust('contract');
      continue;
    }
    if (path.startsWith('apps/ui/')) {
      const file = path.slice(8);
      p.ui = true;
      if (file.startsWith('src/') && !file.endsWith('.test.ts')) {
        // Эти проверки читают файлы по маске через import.meta.glob, вне графа импортов.
        if (/\.(?:ts|svelte|css)$/.test(file)) unit.add('src/lib/design/no-width-media.test.ts');
        if (/\.(?:ts|svelte|css)$/.test(file) && !file.endsWith('.test-helper.ts'))
          unit.add('src/lib/design/no-raw-colors.test.ts');
        if (/\.(?:svelte|css)$/.test(file)) unit.add('src/lib/design/tokens.test.ts');
        if (file.endsWith('.svelte')) unit.add('src/lib/design/icon-sizes.test.ts');
      }
      if (file === 'src/lib/templates/typst-snippets.json') rust('render');
      if (file === 'scripts/licenses.mjs' || file.startsWith('static/licenses/')) p.tools = true;
      if (file === 'src/app.html') p.deploy = true;
      if (file.endsWith('.test.ts')) {
        if (repo.files.includes(file)) unit.add(file);
        else allUnits = true;
      } else if (file.startsWith('e2e/')) {
        if (file.endsWith('.spec.ts')) {
          unit.add('scripts/playwright-config.test.ts');
          if (repo.specs.includes(file.slice(4))) browsers.add(file.slice(4));
          else add(repo.specs);
        } else if (file === 'e2e/support/global-setup.ts') {
          add(flows(repo, 'import'));
          unit.add('scripts/playwright-config.test.ts');
        } else if (
          ['e2e/support/fresh.ts', 'e2e/support/server.mjs', 'e2e/support/server-binary.mjs'].includes(file)
        ) {
          add(repo.specs);
          unit.add('scripts/playwright-config.test.ts');
        } else {
          const consumers = repo
            .affected([file])
            .filter((f) => f.endsWith('.spec.ts'))
            .map((f) => f.slice(4));
          add(consumers.length ? consumers : repo.specs);
        }
      } else if (file === 'playwright.config.ts') {
        add(repo.specs);
        unit.add('scripts/playwright-config.test.ts');
      } else if (
        [
          'static/manifest.webmanifest',
          'static/mywork-192.png',
          'static/mywork-512.png',
          'static/favicon.ico'
        ].includes(file)
      ) {
        if (file !== 'static/favicon.ico') unit.add('src/lib/mobile/manifest.test.ts');
        add(flows(repo, file.endsWith('webmanifest') ? 'mobile-login' : 'smoke'));
      } else if (file === 'static/robots.txt' || file.startsWith('static/licenses/')) {
        p.build = true;
      } else if (
        ['scripts/phone-metadata.mjs', 'scripts/licenses.mjs', 'scripts/check-licenses.mjs'].includes(file)
      ) {
        p.tools = true;
      } else if (file === 'scripts/check-playwright-image.mjs') {
        unit.add('scripts/check-playwright-image.test.ts');
      } else if (file === 'src/test-setup.ts' || file.startsWith('scripts/')) {
        allUnits = true;
      } else if (file === 'src/lib/i18n/ru.ts' && repo.files.includes(file) && before) {
        const scope = dictionaryChange(repo, before(path), after(path));
        if (!scope) fullUI();
        else {
          p.build = true;
          if (scope.defaults || scope.templates) {
            for (const f of repo.files.filter((f) => /^src\/lib\/templates\/.*\.test\.ts$/.test(f)))
              unit.add(f);
          }
          for (const file of scope.readers) {
            if (file.endsWith('.test.ts')) unit.add(file);
            else paths.push(file);
          }
        }
      } else if (file.startsWith('src/') && repo.files.includes(file)) {
        paths.push(file);
      } else {
        if (file.startsWith('package')) p.tools = true;
        fullUI();
      }
      continue;
    }
    if (path.startsWith('apps/desktop/')) {
      p.tools = true;
      if (path.startsWith('apps/desktop/src-tauri/')) {
        p.desktop = true;
        if (path.endsWith('/tauri.conf.json')) add(flows(repo, 'settings updates'));
      }
      continue;
    }
    if (path.startsWith('deploy/') || path === '.dockerignore') {
      p.deploy = p.tools = true;
      if (path.startsWith('deploy/vps/') || path === 'deploy/create-db.sh') p.desktop = true;
      continue;
    }
    if (path.startsWith('crates/')) {
      if (path.startsWith('crates/mw-core/tac/')) {
        p.tac = true;
        continue;
      }
      rust(integrationTarget(path));
      if (path.endsWith('Cargo.toml')) p.tools = true;
      if (/^crates\/[^/]+\/tests\//.test(path)) {
        if (path.endsWith('/rotated.heic')) add(flows(repo, 'mobile-photos'));
        continue;
      }
      if (
        path.startsWith('crates/mw-docs/src/layout_tests/') ||
        [
          'crates/mw-legacy/src/test_support.rs',
          'crates/mw-core/src/attachments/tests.rs',
          'crates/mw-core/src/backups/postgres/tests.rs',
          'crates/mw-docs/src/layout_tests.rs',
          'crates/mw-domain/src/document_template/tests/print.rs',
          'crates/mw-legacy/src/testing.rs'
        ].includes(path)
      )
        continue;
      if (path === 'crates/mw-db/src/testing.rs') {
        p.desktop = true;
        continue;
      }
      if (path === 'crates/mw-legacy/src/fixture.rs') {
        p.desktop = true;
        add(flows(repo, 'import'));
        continue;
      }
      if (path.endsWith('/examples/make_fixture.rs')) {
        p.deploy = true;
        add(flows(repo, 'import'));
        continue;
      }
      if (
        path.endsWith('/src/server.rs') ||
        path === 'crates/mw-api/src/lib.rs' ||
        path === 'crates/mw-server/src/main.rs'
      )
        p.deploy = true;
      if (path.startsWith('crates/mw-api/bindings/') || path.endsWith('/openapi.json')) {
        fullUI();
        continue;
      }
      if (path !== 'crates/mw-server/src/main.rs') p.desktop = true;
      // Значки включаются в Rust и напрямую в сборку Vite, вне графа импортов apps/ui.
      if (/^crates\/mw-qr\/src\/icons\/.*\.png$/.test(path)) {
        p.deploy = p.ui = true;
        for (const file of repo.files)
          if (/^src\/lib\/qr\/.*\.test\.ts$/.test(file)) unit.add(file);
        unit.add('src/lib/templates/props/QrProps.test.ts');
        unit.add('src/lib/labels/editor.test.ts');
      }
      if (path === 'crates/mw-domain/src/permission.rs') {
        p.ui = true;
        unit.add('src/lib/settings/permissions.test.ts');
      }
      if (path === 'crates/mw-domain/src/phone/metadata.json') {
        p.ui = true;
        unit.add('src/lib/format/phone.test.ts');
      }
      if (path === 'crates/mw-domain/src/act_terms_v1.txt') {
        add(
          flows(
            repo,
            'print bulk-print order-dates settings settings-documents settings-readonly template-input'
          )
        );
      } else if (/^crates\/mw-(?:api\/src\/routes|core\/src)\/cash[/.]/.test(path)) {
        add(pageTests(repo, 'src/routes/(app)/cash/+page.svelte'));
        add(flows(repo, 'order-payments order-panel reports stock-load'));
        if (path.startsWith('crates/mw-core/'))
          add(flows(repo, 'intake order-dates bulk mobile-workshop print order-card'));
      } else if (/^crates\/mw-(?:api\/src\/routes|core\/src)\/reports[/.]/.test(path)) {
        add(pageTests(repo, 'src/routes/(app)/reports/+page.svelte'));
        if (path.startsWith('crates/mw-core/'))
          add(flows(repo, 'cash order-columns order-parts order-card order-panel'));
      } else if (
        /^crates\/mw-(?:(?:docs|qr)\/|(?:api\/src\/routes|core\/src|domain\/src)\/(?:document|act_terms))/.test(path)
      ) {
        add(
          flows(
            repo,
            'labels print bulk-print template-* login layout-editor layout-settings settings settings-* intake order-dates order-panel stock-map checklists'
          )
        );
      } else if (path === 'crates/mw-api/src/routes/logo.rs' || path.endsWith('/src/attachments/logo.rs')) {
        add(
          flows(
            repo,
            'settings-logo settings-documents template-movement print bulk-print layout-editor layout-settings'
          )
        );
      } else {
        const rule = scopedServerFlows.find(([pattern]) => pattern.test(path));
        add(rule ? flows(repo, rule[1]) : repo.specs);
      }
      continue;
    }
    if (path.startsWith('apps/pc-diagnostics/')) {
      if (path === 'apps/pc-diagnostics/Cargo.lock') {
        p.tools = true;
        continue;
      }
      if (/^apps\/pc-diagnostics\/src\/(?:main\.rs|bin\/)/.test(path)) continue;
      if (path.startsWith('apps/pc-diagnostics/tests/fixtures/')) {
        rust();
        p.desktop = true;
        add(flows(repo, 'diagnostic*'));
      } else if (/^apps\/pc-diagnostics\/(src\/|data\/|build\.rs|Cargo\.|packaging\/probe-)/.test(path)) {
        rust();
        p.desktop = p.tools = p.deploy = true;
        add(flows(repo, 'diagnostic*'));
      }
      continue;
    }
    if (/^\.github\/workflows\/(?!ci\.yml)/.test(path)) {
      p.tools = true;
      continue;
    }
    full();
  }

  const selectedPages = new Set();
  for (const file of new Set(paths)) {
    const affected = repo.affected([file]);
    const tests = affected.filter((file) => file.endsWith('.test.ts'));
    for (const test of tests) unit.add(test);
    add(affected.filter((f) => f.startsWith('e2e/') && f.endsWith('.spec.ts')).map((f) => f.slice(4)));
    if (file.includes('.test-helper.') && tests.length) continue;
    p.build = true;
    const pages = browserPages(repo, file);
    if (!pages.length || /^src\/lib\/(?:design\/|api\/(?:client|session)\.|i18n\/)/.test(file)) fullUI();
    else for (const page of pages) selectedPages.add(page);
  }
  for (const page of selectedPages) add(pageTests(repo, page));
  const files = [...browsers].sort();
  p.build ||= p.desktop || !!files.length;
  const rustArgs = fullRust
    ? ''
    : [...targets]
        .sort()
        .map((name) => '--test ' + name)
        .join(' ');
  const lintPaths = versionOnlyLock ? changes.filter((f) => f !== 'apps/ui/package-lock.json') : changes;
  return {
    ...p,
    lint: fullLint ? null : lintFiles(repo, lintPaths),
    rustArgs,
    measureClients: fullRust || targets.has('clients'),
    e2e: files.length > 0,
    unit: allUnits ? null : [...unit].sort(),
    browsers: files,
    fixture: files.includes('import.spec.ts')
  };
}

// Ориентиры в секундах по файлам WebKit на Mac, декабрь 2026.
// Более коротким и новым файлам даём средний малый вес. Пересматривать по замерам
// после разделения тяжёлых файлов. Состав тестов от этих значений не зависит.
const weights = {
  'template-movement': 134,
  'template-editor': 122,
  intake: 116,
  layout: 109,
  'layout-settings': 86,
  'template-input': 84,
  'order-panel': 69,
  checklists: 56,
  clients: 49,
  print: 47,
  'settings-documents': 46,
  'order-card': 40,
  'order-payments': 29,
  login: 28,
  'layout-editor': 28,
  cash: 27,
  'warranty-complaint': 26,
  stock: 26,
  layers: 25,
  'help-everywhere': 25,
  table: 24,
  settings: 23,
  reports: 22,
  orders: 21,
  'mobile-login': 21,
  import: 20,
  'order-photos': 19,
  'settings-readonly': 19,
  diagnostics: 19,
  'order-parts': 19
};
export function batches(files) {
  const weight = (file) => weights[file.replace(/\.spec\.ts$/, '')] ?? 9;
  const total = files.reduce((sum, file) => sum + weight(file), 0);
  const groups = Array.from({ length: Math.min(4, files.length, Math.ceil(total / 100)) }, () => ({
    files: [],
    weight: 0
  }));
  for (const file of [...files].sort((a, b) => weight(b) - weight(a))) {
    const target = groups.reduce((a, b) => (a.weight <= b.weight ? a : b));
    target.files.push(file);
    target.weight += weight(file);
  }
  return groups.map((group) => group.files);
}
