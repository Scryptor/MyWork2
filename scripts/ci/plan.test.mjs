import assert from 'node:assert/strict';
import { test } from 'node:test';
import { makePlan, batches } from './plan.mjs';
import { inventory } from './ui.mjs';

const repo = inventory();
const plan = (...files) => makePlan(repo, files);
const ui = (file) => 'apps/ui/src/' + file;
const spec = (name) => 'apps/ui/e2e/' + name + '.spec.ts';

test('сценарий контекстных меню открывает заказы, клиентов, редактор и страницу входа', () => {
  for (const route of ['orders', 'clients', 'settings/context-menus']) {
    const files = plan(ui(`routes/(app)/${route}/+page.svelte`)).browsers;
    assert.ok(files.includes('context-menus.spec.ts'), route);
    assert.ok(files.length < repo.specs.length, route);
  }
  assert.ok(plan(ui('routes/login/+page.svelte')).browsers.includes('context-menus.spec.ts'));
});

for (const [route, scenarios] of [
  ['assignments', ['assignments']],
  ['cash', ['cash']],
  ['reports', ['reports']],
  ['stock', ['stock', 'stock-map']],
  ['labels', ['labels']],
  ['settings/dictionaries', ['settings-dictionaries']]
]) {
  test(`контекстные меню раздела ${route} проверяют его собственные сценарии`, () => {
    const files = plan(ui(`routes/(app)/${route}/+page.svelte`)).browsers;
    for (const name of scenarios) assert.ok(files.includes(name + '.spec.ts'), name);
    assert.ok(!files.includes('context-menus.spec.ts'));
  });
}

test('окно контекстного меню проверяют на стенде и во всех сценариях с вызовом по строке', () => {
  const files = plan(ui('lib/ui/ContextMenu.svelte')).browsers;
  for (const file of plan(ui('routes/design/+page.svelte')).browsers) assert.ok(files.includes(file), file);
  for (const file of repo.specs) {
    const code = repo.read('apps/ui/e2e/' + file);
    if (/contextmenu|Shift\+F10|ContextMenu|button:\s*['"]right['"]/.test(code))
      assert.ok(files.includes(file), file);
  }
  assert.ok(!files.includes('template-editor.spec.ts'));
});

test('неизвестная область или нет исходного прогона — полный набор', () => {
  for (const changes of [null, ['new-module/lib'], ['.github/workflows/ci.yml'], ['scripts/ci/plan.mjs']]) {
    const p = makePlan(repo, changes);
    assert.ok(p.rust && p.desktop && p.deploy && p.tools && p.build && p.ui && p.fixture);
    assert.deepEqual(p.browsers, repo.specs);
    assert.equal(p.unit, null);
  }
});

test('документация, инструкция сервера и заметки о выпуске требуют разных заданий', () => {
  for (const files of [[], ['AGENTS.md', 'docs/images/file.png', 'docs/guide.md']]) {
    const p = plan(...files);
    assert.ok(!p.ui && !p.rust && !p.build && !p.desktop && !p.tools && !p.deploy);
    assert.deepEqual(p.browsers, []);
  }
  const guide = plan('docs/server-deploy.md');
  assert.ok(guide.tools && !guide.build && !guide.rust);
  const notes = plan('docs/releases/3.0.4.md');
  assert.ok(notes.desktop && notes.tools && notes.build);
  assert.deepEqual(notes.browsers, []);
});

test('тест без DOM не запускает сборку, Rust, Tauri или Playwright', () => {
  const p = plan(ui('lib/templates/defaults.test.ts'));
  assert.deepEqual(p.unit, ['src/lib/templates/defaults.test.ts']);
  assert.ok(p.ui && !p.build && !p.rust && !p.desktop && !p.fixture);
  assert.deepEqual(p.browsers, []);
});

test('отдельный сценарий не тянет другие браузерные файлы и генератор импорта', () => {
  const p = plan(spec('cash'));
  assert.ok(p.ui && p.build && !p.desktop && !p.rust && !p.fixture);
  assert.deepEqual(p.unit, ['scripts/playwright-config.test.ts']);
  assert.deepEqual(p.browsers, ['cash.spec.ts']);
  assert.ok(plan(spec('import')).fixture);
});

test('помощники покрываются у всех потребителей, общая конфигурация — во всех файлах', () => {
  assert.deepEqual(plan('apps/ui/e2e/support/clipboard.ts').browsers, [
    'context-menus.spec.ts',
    'reports.spec.ts'
  ]);
  const pdf = plan('apps/ui/e2e/support/pdf.ts');
  assert.ok(pdf.browsers.includes('print.spec.ts'));
  assert.ok(!pdf.browsers.includes('cash.spec.ts'));
  for (const file of ['apps/ui/playwright.config.ts', 'apps/ui/e2e/support/fresh.ts']) {
    const p = plan(file);
    assert.deepEqual(p.browsers, repo.specs);
    assert.ok(p.unit === null || p.unit.includes('scripts/playwright-config.test.ts'));
  }
});

test('касса охватывает компонент и страницу, не редактор актов и не весь Rust', () => {
  const p = plan(ui('lib/cash/Filters.svelte'));
  assert.ok(p.browsers.includes('cash.spec.ts'));
  assert.ok(!p.browsers.includes('template-editor.spec.ts'));
  assert.ok(!p.rust && !p.desktop && !p.deploy && p.ui && p.build);
  assert.ok(p.unit.includes('src/lib/cash/Filters.test.ts'));
  assert.ok(p.unit.includes('src/routes/(app)/cash/page.test.ts'));
  assert.ok(p.unit.includes('src/lib/design/no-width-media.test.ts'));
  assert.ok(!p.unit.includes('src/lib/templates/defaults.test.ts'));
});

test('изменённые интерфейсы объединяются вместе со связями между страницами', () => {
  const editor = ui('lib/templates/SheetPage.svelte');
  const p = plan(editor, spec('cash'), 'deploy/create-db.sh');
  for (const name of [
    'template-editor',
    'settings-documents',
    'settings-logo',
    'settings-readonly',
    'login',
    'layout-editor',
    'cash',
    'template-input',
    'template-movement'
  ])
    assert.ok(p.browsers.includes(name + '.spec.ts'), name);
  assert.ok(!p.browsers.includes('stock-load.spec.ts'));
  assert.ok(p.deploy && p.desktop && !p.rust);
  assert.ok(p.unit.includes('src/lib/templates/SheetPage.test.ts'));
});

test('общие изменения и удалённые зависимости не позволяют сузить браузеры', () => {
  for (const file of [
    'lib/api/client.ts',
    'lib/design/base.css',
    'routes/(app)/+layout.svelte',
    'lib/removed-widget.ts'
  ]) {
    assert.deepEqual(plan(ui(file)).browsers, repo.specs, file);
  }
});

test('замена надписи нового блока не скрывает изменение исполняемого Typst или кода', () => {
  const path = ui('lib/i18n/ru.ts');
  const before =
    "export const ru = {templates: {defaults: {text: 'Текст', code: 'Свой Typst-код'}}} as const;";
  const changed = (after) => makePlan(repo, [path], { before: () => before, after: () => after });
  const text = before.replace("text: 'Текст',", "text: 'Текст акта',");
  assert.notEqual(before, text);
  const p = changed(text);
  assert.deepEqual(p.browsers, []);
  assert.ok(p.unit.includes('src/lib/templates/defaults.test.ts'));
  for (const other of [
    before.replace('Текст', '{заказ.номер}'),
    before.replace('Текст', 'A'.repeat(10001)),
    before.replace('Текст', 'вторая\\nстрока'),
    text + '\nexport const changed = true;',
    before.replace('Свой Typst-код', 'Иной Typst-код'),
    before.replace("text: 'Текст',", 'text: lookup(),')
  ]) {
    assert.ok(changed(other).browsers.includes('template-editor.spec.ts'));
  }
});

test('стандартный договор проверяется через реальную печать и данные, без правки блоков', () => {
  const p = plan('crates/mw-domain/src/act_terms_v1.txt');
  assert.ok(p.rust && p.desktop);
  for (const name of ['print', 'settings-documents', 'template-input'])
    assert.ok(p.browsers.includes(name + '.spec.ts'));
  assert.ok(!p.browsers.includes('template-editor.spec.ts'));
});

test('межпроектные зависимости учитывают данные тестов, VPS, контракты, инструменты выпуска', () => {
  assert.ok(plan(ui('lib/templates/typst-snippets.json')).rust);
  assert.ok(plan('crates/mw-core/tests/fixtures/rotated.heic').browsers.includes('mobile-photos.spec.ts'));
  assert.ok(plan('apps/pc-diagnostics/tests/fixtures/v1/03-keyboard.mwdiag').desktop);
  assert.ok(plan('deploy/vps/vps.py').desktop);
  assert.ok(plan('apps/ui/scripts/licenses.mjs').tools);
  assert.ok(plan('crates/mw-server/src/server.rs').deploy);
  assert.ok(plan('crates/mw-api/bindings/Order.ts').ui);
  assert.ok(plan('apps/desktop/src-tauri/tauri.conf.json').browsers.includes('settings.spec.ts'));
  assert.deepEqual(plan('crates/mw-db/tests/anything.rs').browsers, []);
  assert.deepEqual(plan('apps/desktop/scripts/versions.test.mjs').browsers, []);
});

test('группы не пусты, не пересекаются, сохраняют файл целиком, маленькие наборы не размножаются', () => {
  for (const files of [[], ['cash.spec.ts'], ['cash.spec.ts', 'template-editor.spec.ts'], repo.specs]) {
    const parts = batches(files);
    assert.ok(parts.every((part) => part.length > 0));
    assert.deepEqual(parts.flat().sort(), [...files].sort());
    assert.ok(parts.length <= 4);
  }
  assert.equal(batches(repo.specs).length, 4);
  assert.equal(batches(['cash.spec.ts']).length, 1);
});

test('Tauri использует библиотеку сервера, а UI сверяет номера телефонов и подписи прав с Rust', () => {
  for (const file of ['src/server.rs', 'src/lock.rs', 'Cargo.toml'])
    assert.ok(plan('crates/mw-server/' + file).desktop);
  const permissions = plan('crates/mw-domain/src/permission.rs');
  assert.ok(
    permissions.ui && (!permissions.unit || permissions.unit.includes('src/lib/settings/permissions.test.ts'))
  );
  const phone = plan('crates/mw-domain/src/phone/metadata.json');
  assert.ok(phone.ui && (!phone.unit || phone.unit.includes('src/lib/format/phone.test.ts')));
});

test('удалённый сценарий не попадает в фильтр запуска, новые проверяются на правильные серверы', () => {
  const p = plan(spec('removed'), spec('cash'));
  assert.deepEqual(p.browsers, repo.specs);
  assert.ok(p.unit.includes('scripts/playwright-config.test.ts'));
  assert.ok(
    plan(ui('routes/(app)/settings/users/+page.svelte')).browsers.includes('settings-dictionaries.spec.ts')
  );
});

test('от документов зависят в том числе заказ с датой и PDF осмотра, подготовка импорта влияет на перенос', () => {
  for (const file of [
    'crates/mw-api/src/routes/documents.rs',
    'crates/mw-core/src/documents/checklist.rs',
    'crates/mw-docs/src/lib.rs'
  ]) {
    const p = plan(file);
    for (const name of [
      'checklists',
      'order-dates',
      'settings',
      'template-editor',
      'template-input',
      'template-movement',
      'layout-editor',
      'layout-settings'
    ])
      assert.ok(p.browsers.includes(name + '.spec.ts'), file);
  }
  for (const file of ['apps/ui/e2e/support/global-setup.ts', 'crates/mw-legacy/examples/make_fixture.rs']) {
    const p = plan(file);
    assert.deepEqual(p.browsers, ['import.spec.ts']);
    assert.ok(p.fixture && !p.desktop);
  }
  assert.ok(plan('crates/mw-server/src/main.rs').deploy);
  const licenses = plan('apps/ui/static/licenses/RUST.txt');
  assert.ok(licenses.tools && licenses.build && !licenses.browsers.length);
});

test('для правок интеграционных тестов Cargo выбирает существующие цели, общая фикстура расширяет выбор', () => {
  const clients = 'crates/mw-core/tests/clients.rs';
  const templates = 'crates/mw-api/tests/documents/document_templates.rs';
  const p = plan(clients, templates, spec('cash'));
  assert.equal(p.rustArgs, '--test clients --test documents');
  assert.equal(plan(templates).rustArgs, '--test documents');
  for (const f of [
    'crates/mw-core/src/clients.rs',
    'crates/mw-core/tests/common/mod.rs',
    'crates/mw-core/tests/removed.rs',
    'crates/mw-core/tests/fixtures/rotated.heic'
  ]) {
    assert.equal(plan(clients, f).rustArgs, '');
  }
  const python = plan('crates/mw-core/tac/prepare.py');
  assert.ok(python.tac && !python.rust && !python.build);
});

test('собственная версия требует проверки контракта, сборки и согласованности, смена зависимости — всего набора', () => {
  const manifest = 'Cargo.toml';
  const lock = 'Cargo.lock';
  const npm = 'apps/ui/package-lock.json';
  const api = 'crates/mw-api/openapi.json';
  const inputs = [manifest, lock, npm, api];
  const input = {
    [manifest]: '[workspace.package]\nversion = "1.0.0"\n',
    [lock]:
      '[[package]]\nname = "mw-core"\nversion = "1.0.0"\n[[package]]\nname = "other"\nversion = "8.9.100"\n',
    [npm]:
      '{"version":"1.0.0","packages":{"":{"version":"1.0.0"},"node_modules/other":{"version":"8.9.100"}}}',
    [api]: '{"info":{"version":"1.0.0"}}'
  };
  const before = (path) => input[path];
  const change = (path) => before(path).replaceAll('1.0.0', '8.9.100');
  const dependency = (path) => change(path).replaceAll('other', 'other2');
  for (const path of [lock, npm])
    assert.deepEqual(makePlan(repo, [path], { before, after: dependency }).browsers, repo.specs);
  const p = makePlan(repo, inputs, { before, after: change });
  assert.deepEqual(p.browsers, []);
  assert.ok(p.tools && p.rust && p.build);
  assert.equal(p.rustArgs, '--test contract');
  for (const path of inputs) {
    const other = (file) => change(file) + (file === path ? '\nnot-an-expected-change' : '');
    assert.deepEqual(makePlan(repo, inputs, { before, after: other }).browsers, repo.specs, path);
  }
});

test('удалённый словарь и новый неизвестный маршрут запускают полную проверку интерфейса', async () => {
  const path = 'src/lib/i18n/ru.ts';
  const without = { ...repo, files: repo.files.filter((file) => file !== path) };
  const p = makePlan(without, ['apps/ui/' + path], {
    before: () => 'old',
    after: () => {
      throw Error('нет файла');
    }
  });
  assert.deepEqual(p.browsers, repo.specs);
  const { pageTests } = await import('./ui.mjs');
  assert.deepEqual([...pageTests(repo, 'src/routes/(app)/settings/new/+page.svelte')], repo.specs);
});

test('общие проверки стилей охватывают Svelte-обёртки без запуска сборки', () => {
  const p = plan(ui('lib/cash/FiltersHarness.test-helper.svelte'));
  assert.ok(!p.build && !p.browsers.length);
  assert.ok(p.unit.includes('src/lib/design/icon-sizes.test.ts'));
});

test('проверки Rust вне поставки и примеры импорта не требуют всех браузеров', () => {
  const p = plan('crates/mw-docs/src/layout_tests.rs');
  assert.ok(p.rust && !p.desktop);
  assert.deepEqual(p.browsers, []);
  const fixture = plan('crates/mw-legacy/src/fixture.rs');
  assert.ok(fixture.desktop && fixture.rust);
  assert.deepEqual(fixture.browsers, ['import.spec.ts']);
});

test('тяжёлый замер нужен клиентам, но не отдельной проверке их слияния', () => {
  assert.equal(plan('crates/mw-core/tests/clients.rs').measureClients, true);
  assert.equal(plan('crates/mw-core/tests/clients_merge.rs').measureClients, false);
  assert.equal(plan('crates/mw-core/src/clients.rs').measureClients, true);
});

test('диалог приёмки, настройки сети, карточка и список открываются разными сценариями', () => {
  const check = (path, yes, no) => {
    const p = plan(ui(path));
    for (const name of yes) assert.ok(p.browsers.includes(name + '.spec.ts'), path + ' → ' + name);
    for (const name of no) assert.ok(!p.browsers.includes(name + '.spec.ts'), path + ' → ' + name);
  };
  check(
    'lib/intake/IntakeSheet.svelte',
    ['intake', 'mobile-workshop', 'order-handoffs', 'help-everywhere'],
    ['template-editor', 'table']
  );
  check(
    'routes/(app)/settings/general/+page.svelte',
    ['settings', 'diagnostic-network', 'master-rates', 'layout-settings'],
    ['template-editor', 'order-payments', 'layout', 'layout-editor']
  );
  check(
    'routes/(app)/cash/+page.svelte',
    ['cash', 'import', 'warranty-refund', 'stock-operations'],
    ['stock-load', 'template-editor']
  );
  check(
    'routes/(app)/templates/[kind]/+page.svelte',
    [
      'stock-map',
      'settings-logo',
      'login',
      'template-editor',
      'template-movement',
      'template-input',
      'layout-editor'
    ],
    ['intake', 'table', 'layout', 'layout-settings']
  );
  check('routes/capture/Capture.svelte', ['mobile-photos'], ['template-editor', 'cash']);
  check(
    'lib/app/AppTopBar.svelte',
    ['intake', 'app', 'login', 'mobile-scan', 'layout'],
    ['table', 'template-editor']
  );
  check('routes/(app)/orders/[id]/+page.svelte', ['order-card'], ['template-editor', 'table']);
  assert.ok(plan('crates/mw-api/src/routes/cash.rs').browsers.includes('stock-load.spec.ts'));
});

test('чистый код или строка в словаре редактора проверяет все её потребители без посторонних разделов', () => {
  const before = "export const ru = { templates: { sheet: 'Лист' } } as const;";
  const p = makePlan(repo, [ui('lib/i18n/ru.ts')], {
    before: () => before,
    after: () => before.replace("'Лист'", "(n:number) => n + ' лист'")
  });
  assert.ok(
    p.browsers.includes('template-editor.spec.ts') && p.browsers.includes('settings-documents.spec.ts')
  );
  assert.ok(!p.browsers.includes('cash.spec.ts'));
  assert.ok(p.unit.includes('src/lib/templates/TemplatePreview.test.ts'));
});

test('диалоги склада и комментарии открывают также из карточки и мобильной мастерской', () => {
  const dialog = plan(ui('lib/stock/StockPickDialog.svelte'));
  const comments = plan(ui('lib/orders/OrderComments.svelte'));
  for (const name of ['order-parts', 'stock-compatibility'])
    assert.ok(dialog.browsers.includes(name + '.spec.ts'));
  for (const name of ['mobile-workshop', 'login', 'order-comments', 'network-intake', 'order-panel'])
    assert.ok(comments.browsers.includes(name + '.spec.ts'));
  for (const p of [dialog, comments]) assert.ok(!p.browsers.includes('template-editor.spec.ts'));
  const panel = plan(ui('lib/orders/OrderPanel.svelte'));
  for (const p of [dialog, comments, panel]) assert.ok(p.browsers.includes('context-menus.spec.ts'));
  assert.ok(panel.browsers.includes('template-input.spec.ts') && panel.browsers.includes('cash.spec.ts'));
  assert.ok(panel.browsers.includes('stock-compatibility.spec.ts'));
  assert.ok(!panel.browsers.includes('table.spec.ts') && !panel.browsers.includes('template-editor.spec.ts'));
});

test('обе страницы мобильной камеры учитывают отложенный импорт из разметки', () => {
  for (const file of ['src/routes/capture/Capture.svelte', 'src/routes/pair/Pair.svelte']) {
    const route = file.replace(/\/[^/]+$/, '/+page.svelte');
    assert.ok(repo.affected([file]).includes(route), file);
  }
});

test('отдельные базы редактора распределяются между исполнителями, общие помощники включают всех потребителей', () => {
  const editor = repo.specs.filter((file) => file.startsWith('template-'));
  assert.equal(editor.length, 3);
  assert.deepEqual(plan('apps/ui/e2e/support/templates.ts').browsers, [
    'layout-editor.spec.ts',
    'settings-documents.spec.ts',
    ...editor
  ]);
  for (const files of [repo.specs, plan(ui('lib/templates/SheetPage.svelte')).browsers]) {
    const groups = batches(files);
    assert.equal(groups.filter((g) => g.some((f) => editor.includes(f))).length, editor.length);
  }
  const logo = plan('crates/mw-core/src/attachments/logo.rs');
  assert.ok(logo.browsers.includes('template-movement.spec.ts'));
  const screens = plan('apps/ui/e2e/support/layout-scenes.ts');
  assert.deepEqual(screens.browsers, ['layout-editor.spec.ts', 'layout-settings.spec.ts', 'layout.spec.ts']);
});

test('снимки проекта, лицензия и отдельный исполняемый файл диагностики не требуют двух браузеров и общей базы', () => {
  for (const path of [
    'output/imagegen/guide.png',
    'LICENSE',
    'apps/pc-diagnostics/Cargo.lock',
    'apps/pc-diagnostics/src/main.rs',
    'apps/pc-diagnostics/src/bin/load-worker.rs',
    'scripts/ci/check.test.mjs'
  ]) {
    const p = plan(path);
    assert.ok(!p.desktop && !p.rust && !p.e2e && !p.build, path);
  }
  assert.ok(plan('LICENSE').tools && plan('apps/pc-diagnostics/Cargo.lock').tools);
  assert.ok(plan('apps/pc-diagnostics/src/lib.rs').rust);
  assert.ok(!plan('clippy.toml').e2e);
});

test('редактирование манифеста сохраняет проверку форматирования, одна перестановка пробелов не считается сменой версии', async () => {
  const { ownVersion } = await import('./cargo.mjs');
  const file = 'apps/ui/package.json';
  const before = () => '{ "version": "3.0.4" }';
  const change = () => before().replace('3.0.4', '3.0.5');
  assert.equal(
    ownVersion(file, before, () => JSON.stringify(JSON.parse(before()))),
    false
  );
  const p = makePlan(repo, [file], { before, after: change });
  assert.ok(p.build && p.ui && !p.e2e);
  assert.deepEqual(p.unit, []);
});

test('изменение единственного теста компонента и стандартной подписи экономит браузеры также при совместной правке', () => {
  const ru = ui('lib/i18n/ru.ts');
  const original = repo.read(ru);
  const edited = original.replace(
    /(templates: \{[\s\S]*?defaults: \{[\s\S]*?fieldLabel: ')[^']+/,
    '$1Другое поле документа'
  );
  assert.notEqual(edited, original);
  const change = makePlan(repo, [ru, ui('lib/templates/defaults.test.ts')], {
    before: () => original,
    after: () => edited
  });
  assert.ok(change.ui && change.build && !change.e2e && !change.fixture);
  assert.ok(change.unit.includes('src/lib/templates/defaults.test.ts'));
  assert.ok(change.unit.includes('src/lib/design/no-raw-colors.test.ts'));
  assert.ok(change.unit.includes('src/lib/design/no-width-media.test.ts'));
});

test('локальные правки проверяются форматтером и линтером точечно, конфигурация и зависимости — целиком', () => {
  const cash = 'src/routes/(app)/cash/page.test.ts';
  assert.deepEqual(plan('apps/ui/' + cash, spec('cash')).lint, ['e2e/cash.spec.ts', cash]);
  assert.deepEqual(plan(ui('lib/i18n/ru.ts')).lint, ['src/lib/i18n/ru.ts']);
  for (const file of [
    'eslint.config.js',
    '.prettierrc',
    'package-lock.json',
    'tsconfig.json',
    'vite.config.ts'
  ])
    assert.equal(plan('apps/ui/' + file).lint, null, file);
  assert.equal(makePlan(repo, null).lint, null);
  assert.equal(plan('scripts/ci/plan.mjs').lint, null);
  assert.equal(plan('apps/ui/src/removed.ts').lint, null);
  assert.deepEqual(plan('crates/mw-domain/src/permission.rs').lint, []);
});

test('надпись в другом разделе словаря проверяет его потребителей, без редактора актов', () => {
  const file = ui('lib/i18n/ru.ts');
  const label = "export const ru = {backups:{listFailed:'Копии'},orderComments:{title:'Записи'}} as const;";
  const change = (text) => makePlan(repo, [file], { before: () => label, after: () => text });
  const copy = change(label.replace('Копии', 'Мои копии'));
  assert.ok(copy.browsers.includes('backups.spec.ts'));
  assert.ok(copy.unit.includes('src/lib/settings/backups-page.test.ts'));
  assert.ok(
    !copy.browsers.includes('template-editor.spec.ts') && !copy.browsers.includes('order-comments.spec.ts')
  );
  const both = change(label.replace('Копии', 'Мои копии').replace('Записи', 'Сообщения'));
  assert.ok(both.browsers.includes('backups.spec.ts') && both.browsers.includes('order-comments.spec.ts'));
  assert.ok(!both.browsers.includes('template-input.spec.ts'));
  assert.deepEqual(change(label.replace("'Копии'", 'makeLabel()')).browsers, repo.specs);
  assert.deepEqual(change(label.replace('Копии', 'Другая') + '\nconst x = 42;').browsers, repo.specs);
});

test('тестовые модули и отдельные маршруты сервера не требуют всей оболочки', () => {
  for (const path of [
    'crates/mw-docs/src/layout_tests/act_band.rs',
    'crates/mw-legacy/src/test_support.rs'
  ]) {
    const p = plan(path);
    assert.ok(p.rust && !p.e2e && !p.desktop, path);
  }
  const dependencies = [
    ['crates/mw-api/src/routes/exports.rs', ['exports']],
    ['crates/mw-core/src/export/xlsx.rs', ['exports', 'reports', 'cash']],
    ['crates/mw-api/src/routes/backups.rs', ['backups']],
    ['crates/mw-core/src/backups/settings.rs', ['backups', 'import']],
    ['crates/mw-api/src/routes/legacy_import.rs', ['import', 'layout-settings']],
    ['crates/mw-core/src/tac/catalog.bin', ['imei', 'intake']],
    ['crates/mw-core/src/master_rates.rs', ['master-rates', 'reports', 'order-payments']],
    ['crates/mw-api/src/routes/assignments.rs', ['assignments']],
    ['crates/mw-api/src/routes/diagnostics.rs', ['diagnostics', 'diagnostic-network']]
  ];
  for (const [path, specs] of dependencies) {
    const p = plan(path);
    assert.ok(p.rust && p.desktop, path);
    for (const name of specs) assert.ok(p.browsers.includes(name + '.spec.ts'), path + ' ' + name);
    assert.ok(!p.browsers.some((file) => file.startsWith('template-')), path);
  }
  assert.deepEqual(plan('crates/mw-api/src/middleware.rs').browsers, repo.specs);
  assert.deepEqual(plan('crates/mw-db/src/connect.rs').browsers, repo.specs);
});

test('если указанный в правиле сценарий переименовали, оставшаяся часть списка недостаточна', async () => {
  const { flows } = await import('./ui.mjs');
  const renamed = {
    ...repo,
    specs: repo.specs.map((f) => (f === 'cash.spec.ts' ? 'new-register.spec.ts' : f)).sort()
  };
  assert.deepEqual(flows(renamed, 'import cash'), renamed.specs);
  assert.deepEqual(flows(renamed, 'import missing-*'), renamed.specs);
});

test('смена номера во время выпуска не включает полную проверку стиля через package-lock', () => {
  const file = 'apps/ui/package.json';
  const lock = 'apps/ui/package-lock.json';
  const before = (path) =>
    path === file ? '{"version":"1.2.3"}' : '{"version":"1.2.3","packages":{"":{"version":"1.2.3"}}}';
  const after = (path) => before(path).replaceAll('1.2.3', '1.2.4');
  const files = [file, lock, ui('lib/templates/defaults.test.ts')];
  assert.deepEqual(makePlan(repo, files, { before, after }).lint, [
    'package.json',
    'src/lib/templates/defaults.test.ts'
  ]);
  assert.equal(
    makePlan(repo, files, {
      before,
      after: (p) => (p === lock ? after(p).replace('packages', 'changed') : after(p))
    }).lint,
    null
  );
});

test('для компонента сохраняются сканеры исходников без посторонних проверок дизайн-системы', () => {
  const p = plan(ui('lib/cash/Filters.svelte'));
  const selected = p.unit.filter((f) => f.startsWith('src/lib/design/'));
  assert.deepEqual(
    selected,
    ['icon-sizes', 'no-raw-colors', 'no-width-media', 'tokens'].map((n) => 'src/lib/design/' + n + '.test.ts')
  );
  const helper = plan(ui('lib/templates/editor-fixtures.test-helper.ts'));
  assert.ok(helper.unit.includes('src/lib/design/no-width-media.test.ts'));
  assert.ok(!helper.build && !helper.e2e);
});

test('значки и манифест проверяются при загрузке и разборе без обхода остального интерфейса', () => {
  for (const file of ['mywork-192.png', 'mywork-512.png', 'favicon.ico', 'manifest.webmanifest']) {
    const p = plan('apps/ui/static/' + file);
    assert.ok(p.ui && p.build && !p.desktop && !p.rust && !p.fixture);
    assert.deepEqual(p.browsers, [file.endsWith('webmanifest') ? 'mobile-login.spec.ts' : 'smoke.spec.ts']);
    if (file !== 'favicon.ico') assert.ok(p.unit.includes('src/lib/mobile/manifest.test.ts'));
  }
});

test('отдельный заголовок настройки печати проверяет её читателей, без меню массовой печати и редактора', () => {
  const locale = ui('lib/i18n/ru.ts');
  const before = repo.read(locale);
  const after = before.replace(/(browserTitle: ')[^']+/, '$1Другая подсказка PDF для браузера');
  assert.notEqual(before, after);
  const p = makePlan(repo, [locale], { before: () => before, after: () => after });
  assert.ok(p.unit.includes('src/lib/settings/print-settings-page.test.ts'));
  const page = plan(ui('routes/(app)/settings/print/+page.svelte'));
  assert.deepEqual(p.browsers, page.browsers);
  assert.deepEqual(p.browsers, [
    'labels.spec.ts',
    'layout-settings.spec.ts',
    'print.spec.ts',
    'settings-documents.spec.ts',
    'settings-readonly.spec.ts'
  ]);
});

test('динамический выбор поля и передача целой группы словаря сохраняют проверку читателя', async () => {
  const { dictionaryChange } = await import('./ui.mjs');
  const locale = 'src/lib/i18n/ru.ts';
  const before = "export const ru={cash:{sum:'Сумма',total:'Итого'}};";
  const after = before.replace('Итого', 'Общая сумма');
  const files = ['dynamic', 'direct', 'group', 'neighbor', 'alias', 'passed', 'aliasNeighbor'];
  const bodies = [
    'ru.cash[field]',
    'ru.cash.total',
    'first(ru.cash)',
    'ru.cash.sum',
    'const t = ru.cash; use(t.total);',
    'const t = ru.cash; use(t);',
    'const t = ru.cash; use(t.sum);'
  ];
  const fake = {
    affected: () => [locale, ...files],
    read: (path) => "import { ru } from '#lib/i18n/ru.js';\n" + bodies[files.indexOf(path.slice(8))]
  };
  assert.deepEqual(dictionaryChange(fake, before, after).readers, [
    'dynamic',
    'direct',
    'group',
    'alias',
    'passed'
  ]);
});
test('вкладка этикеток, заказ, карта, приём и выбор принтера запускают проверку термопечати', () => {
  for (const file of [
    'routes/(app)/labels/+page.svelte',
    'routes/(app)/settings/print/+page.svelte',
    'routes/(app)/orders/+page.svelte',
    'lib/intake/IntakeSheet.svelte',
    'lib/stock/StockPanel.svelte',
    'lib/labels/ThermalDialog.svelte'
  ])
    assert.ok(plan(ui(file)).browsers.includes('labels.spec.ts'), file);
  for (const file of [
    'crates/mw-core/src/labels/queue.rs',
    'crates/mw-thermal/src/lib.rs',
    'crates/mw-core/src/documents.rs',
    'crates/mw-api/src/routes/labels.rs'
  ]) {
    const p = plan(file);
    assert.ok(p.rust && p.browsers.includes('labels.spec.ts'), file);
  }
  const labels = plan(ui('routes/(app)/labels/+page.svelte'));
  assert.ok(!labels.browsers.includes('stock-load.spec.ts'));
});

test('общие значки QR нужны печатным формам, этикеткам и сборке интерфейса в Docker', () => {
  for (const file of ['crates/mw-qr/src/lib.rs', 'crates/mw-qr/src/icons/vk.png']) {
    const p = plan(file);
    assert.ok(p.rust && p.desktop && p.build, file);
    for (const spec of ['template-editor', 'labels', 'print'])
      assert.ok(p.browsers.includes(spec + '.spec.ts'), file);
    assert.ok(!p.browsers.includes('stock-load.spec.ts'), file);
    if (file.endsWith('.png')) {
      assert.ok(p.deploy && p.ui);
      assert.ok(p.unit.includes('src/lib/templates/props/QrProps.test.ts'));
      assert.ok(p.unit.includes('src/lib/qr/labels.test.ts'));
    }
  }
});
