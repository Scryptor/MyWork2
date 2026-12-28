import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = new URL('../../../.github/workflows/', import.meta.url);

const parsed = new Map();
function workflow(file) {
	if (parsed.has(file)) return parsed.get(file);
	const input = readFileSync(new URL(file, root));
	const json = execFileSync('ruby', ['-ryaml', '-rjson', '-e', 'puts JSON.generate(YAML.load(STDIN.read))'], { input });
	parsed.set(file, JSON.parse(json));
	return parsed.get(file);
}

test('ни одно задание GitHub не требует Mac, включая ручные сборки и проверку тега', () => {
	for (const file of readdirSync(root).filter(name => /\.ya?ml$/.test(name))) {
		const { jobs } = workflow(file);
		for (const [name, job] of Object.entries(jobs)) {
			if (job.uses) continue;
			const runner = job['runs-on'];
			// Разрешены только два вида фиксированных машин и матрицы из них.
			const matrix = job.strategy?.matrix;
			const os = runner === '${{ matrix.os }}'
				? [...(matrix.os ?? []), ...(matrix.include ?? []).filter(item => Object.hasOwn(item, 'os')).map(item => item.os)]
				: [runner];
			assert.ok(os.length);
			for (const machine of os) assert.match(machine, /^(windows|ubuntu)-(latest|\d+(?:\.\d+)?)$/, file + ' / ' + name + ' / ' + machine);
		}
	}
});

test('диагностика проверяется на Windows при изменениях её кода и сборки', () => {
	const config = workflow('diagnostics.yml');
	const events = config.on ?? config.true;
	assert.deepEqual(events.push.branches, ['**']);
	for (const event of [events.push, events.pull_request]) {
		assert.deepEqual(event.paths, ['apps/pc-diagnostics/**', '!**/*.md', 'rust-toolchain.toml', '.github/workflows/diagnostics.yml']);
	}
	assert.deepEqual(config.permissions, { contents: 'read' });
	const job = config.jobs.diagnostics;
	assert.equal(job['runs-on'], 'windows-latest');
	assert.equal(job.defaults.run['working-directory'], 'apps/pc-diagnostics');
	const commands = job.steps.map(s => s.run).join('\n');
	for (const check of ['MWDIAG_TEST_SIGNED_DLL',
		'dotnet restore sensors/tests/ProbeHost.Tests.csproj --locked-mode',
		'dotnet test sensors/tests/ProbeHost.Tests.csproj --no-restore',
		'packaging/tests/package.ps1', 'packaging/tests/notices.ps1']) assert.ok(commands.includes(check), check);
	assert.ok(job.steps.some(s => s.run === 'cargo test --locked --features loopback-tests --no-fail-fast'));
	const signature = job.steps.find(s => s.run?.includes('MWDIAG_TEST_SIGNED_DLL'))?.run;
	assert.match(signature, /--lib win::elevation::tests::check_public_runtime_signature -- --ignored --exact/);
	assert.match(signature, /\$LASTEXITCODE.*1 passed/);
	assert.doesNotMatch(JSON.stringify(config), /secrets\.|--features signed-package/);
});

test('зависимости проверяются на известные уязвимости', () => {
	const config = workflow('advisories.yml');
	const events = config.on ?? config.true;
	assert.ok(events.schedule?.some(event => event.cron));
	assert.ok(Object.hasOwn(events, 'workflow_dispatch'));
	assert.deepEqual(config.permissions, { contents: 'read' });
	const job = config.jobs.advisories;
	assert.equal(job['runs-on'], 'ubuntu-24.04');
	for (const command of [
		'cargo deny check advisories',
		'cargo deny --manifest-path apps/desktop/src-tauri/Cargo.toml --config deny.toml check advisories',
		'npm ci --ignore-scripts',
		'npm audit --omit=dev --audit-level=high'
	]) {
		const step = job.steps.find(item => item.run === command);
		assert.ok(step, command);
		assert.match(step.if, /!cancelled\(\)/);
		if (command.startsWith('npm ')) assert.equal(step['working-directory'], 'apps/ui');
	}
});

test('настольная программа проверяется без dev-зависимостей', () => {
	const steps = workflow('ci.yml').jobs.desktop.steps;
	const format = steps.findIndex(step => step.name === 'Format');
	assert.ok(format >= 0);
	const check = steps[format + 1];
	assert.equal(check.run, 'cargo check --workspace --locked');
	assert.equal(check.if, undefined);
});

test('GitHub не обрезает список правок до сравнения в Git', () => {
	const ci = workflow('ci.yml');
	const events = ci.on ?? ci.true; // YAML 1.1 читает on как true.
	for (const event of [events.push, events.pull_request]) {
		assert.ok(!event?.paths && !event?.['paths-ignore']);
	}
	for (const name of ['push', 'pull_request', 'workflow_dispatch']) assert.ok(Object.hasOwn(events, name));
});

test('задания и подготовка запускаются по единому плану', () => {
	const { jobs } = workflow('ci.yml');
	const { tested } = jobs;
	const checkout = tested.steps.find(s => s.uses?.startsWith('actions/checkout@'));
	assert.ok(checkout.with['fetch-depth'] >= 2 || checkout.with['fetch-depth'] === 0);
	assert.equal(checkout.with['persist-credentials'], false);
	assert.equal(tested.permissions.actions, 'read');
	assert.ok(tested.steps.some(s => s.run?.includes('node --test scripts/ci/*.test.mjs')));
	assert.equal(tested.steps.find(s => s.id === 'check').run, 'node scripts/ci/check.mjs --ci');
	assert.equal(tested.outputs.plan, '${{ steps.check.outputs.plan }}');
	const flags = {
		deploy: 'deploy', tools: 'tools', ui: 'ui', 'ui-build': 'build', desktop: 'desktop',
		rust: 'rust', postgres: 'rust', 'e2e-server': 'e2e', 'ui-e2e': 'e2e'
	};
	for (const [id, flag] of Object.entries(flags)) {
		assert.ok([jobs[id].needs].flat().includes('tested'), id);
		assert.equal(jobs[id].if, 'fromJSON(needs.tested.outputs.plan).' + flag, id);
	}
	const generator = jobs['e2e-server'].steps.find(s => s.run?.includes('--example make_fixture'));
	assert.equal(generator.if, 'fromJSON(needs.tested.outputs.plan).fixture');
	assert.ok(jobs.tools.steps.some(s => s.run?.includes('node --test scripts/*.test.mjs')));
	assert.ok(!jobs.desktop.steps.some(s => s.run?.includes('node --test scripts/*.test.mjs')));
});

test('Cargo в CI не меняет файлы блокировки', () => {
	const { jobs } = workflow('ci.yml');
	for (const name of ['rust', 'postgres', 'desktop', 'e2e-server']) {
		const commands = jobs[name].steps.flatMap(step => (step.run ?? '').split('\n'))
			.filter(command => /^\s*cargo (check|clippy|test|build)\b/.test(command));
		assert.ok(commands.length > 0, name);
		for (const command of commands) assert.ok(command.split(' -- ')[0].split(/\s+/).includes('--locked'), command);
	}
});

test('Rust проходит один раз на каждой ОС, на Linux сразу с обеими БД', () => {
	const { rust, postgres, tested, desktop, 'e2e-server': server } = workflow('ci.yml').jobs;
	const tests = job => job.steps.filter(step => step.run?.includes('cargo test --workspace --locked'));
	assert.deepEqual(tests(rust).map(step => step.if), ["runner.os == 'Windows'"]);
	assert.deepEqual(tests(postgres).map(step => step.if), [undefined]);
	assert.equal(rust.if, postgres.if);
	assert.ok(postgres.services.postgres);
	assert.ok(postgres.env.MW_TEST_PG_URL);
	assert.ok(rust.steps.some(step => step.run === 'cargo check --workspace --locked'));
	assert.ok(rust.steps.some(step => step.run?.includes('cargo clippy --workspace') && step.run.includes('--all-targets')));
	for (const job of [rust, postgres]) {
		assert.equal(job.env.MW_RUST_TESTS, '${{ fromJSON(needs.tested.outputs.plan).rustArgs }}');
		assert.equal(tests(job)[0].shell, 'bash');
		assert.match(tests(job)[0].run, /\$MW_RUST_TESTS/);
	}
	const catalog = tested.steps.filter(step => step.run === 'python3 -I -B -m unittest discover -s crates/mw-core/tac');
	assert.deepEqual(catalog.map(step => step.if), ['fromJSON(steps.check.outputs.plan).tac']);
	for (const job of [rust, postgres]) assert.equal(job.env.CARGO_PROFILE_TEST_DEBUG, '0');
	for (const job of [rust, desktop, server]) assert.equal(job.env.CARGO_PROFILE_DEV_DEBUG, '0');
});

test('проверки обновления Tauri выполняются с обеими базами на Linux за один прогон', () => {
	const job = workflow('ci.yml').jobs.desktop;
	const tests = job.steps.filter(step => step.run?.includes('cargo test --locked'));
	assert.equal(tests.length, 1);
	assert.equal(tests[0].shell, 'bash');
	// Исполняем сам шаг с подменой внешних команд. Проверяем адрес, код выхода и снятие контейнера.
	const commands = `
		PATH=''
		unset MW_TEST_PG_URL
		exec 3>&1
		docker() {
			case "$1" in
				run) [[ "$*" == *postgres:17* ]] || return 8; echo temporary ;;
				port) [[ "$2" == temporary ]] || return 9; echo 127.0.0.1:50071 ;;
				exec) [[ "$2" == temporary && "$3" == pg_isready ]] ;;
				stop) echo "stop $2" >&3 ;;
				*) return 10 ;;
			esac
		}
		cargo() { echo "$* $MW_TEST_PG_URL" >&3; return "$CARGO_RESULT"; }
	`;
	for (const [os, status] of [['Windows', 0], ['Linux', 0], ['Linux', 7]]) {
		const result = spawnSync('bash', ['-eo', 'pipefail', '-c', commands + tests[0].run], {
			encoding: 'utf8', env: { ...process.env, RUNNER_OS: os, CARGO_RESULT: String(status) }
		});
		assert.equal(result.status, status, result.stderr);
		const db = os === 'Linux' ? 'postgres://postgres:postgres@127.0.0.1:50071/postgres\nstop temporary' : '';
		assert.equal(result.stdout, 'test --locked ' + db + '\n');
	}
});

test('замер фильтра «Похожие» использует уже собранные тесты всего рабочего пространства', () => {
	const { postgres } = workflow('ci.yml').jobs;
	assert.ok(postgres.env.MW_TEST_PG_URL);
	const commands = postgres.steps.map(step => step.run?.trim());
	const all = commands.findIndex(command => command?.includes('cargo test --workspace'));
	const speed = commands.findIndex(command => command?.startsWith(
		'cargo test --locked --workspace --test clients duplicates_filter_is_fast_on_many_clients -- --ignored --exact --show-output'
	));
	assert.ok(all >= 0 && speed > all);
	// Cargo завершает команду успешно и при пустом выборе. Проверяем сам шаг CI на его выводе.
	const run = (input, status = 0) => execFileSync('bash', [
		'-eo', 'pipefail', '-c', `cargo() { cat; return ${status}; }\n${commands[speed]}`
	], { input, encoding: 'utf8', stdio: 'pipe' });
	const sqlite = 'sqlite: 100ms\n';
	const postgresTime = 'postgres: 500ms\n';
	const both = sqlite + postgresTime;
	assert.equal(run(both), both);
	for (const missing of ['running 0 tests\n', sqlite, postgresTime, both + both]) {
		assert.throws(() => run(missing));
	}
	assert.throws(() => run(both, 101));
	assert.equal(postgres.steps[speed].shell, 'bash');
	assert.equal(postgres.steps[speed].if, 'fromJSON(needs.tested.outputs.plan).measureClients');
});

test('обеим платформам Tauri и всем частям Playwright достаётся одна сборка интерфейса', () => {
	const jobs = workflow('ci.yml').jobs;
	const build = jobs['ui-build'];
	assert.ok(build?.steps.some(step => step.run === 'npm run build'));
	const upload = build.steps.find(step => step.uses?.startsWith('actions/upload-artifact@'));
	assert.equal(upload.with.path, 'apps/ui/build');
	for (const job of [jobs.desktop, jobs['ui-e2e']]) {
		assert.ok(job.needs.includes('ui-build'));
		assert.ok(!job.steps.some(step => step.run === 'npm run build'));
		const download = job.steps.find(step => step.uses?.startsWith('actions/download-artifact@')
			&& step.with.name === upload.with.name);
		assert.equal(download.with.path, upload.with.path);
	}
	const ui = JSON.parse(readFileSync(new URL('../../apps/ui/package.json', root), 'utf8'));
	assert.ok(ui.scripts.verify.includes('npm run verify:checks'));
	assert.ok(ui.scripts.verify.includes('npm run build'));
	assert.ok(!ui.scripts['verify:checks'].includes('npm run build'));
	assert.ok(ui.scripts['verify:checks'].includes('npm run verify:static'));
	const checks = jobs.ui.steps.find(step => step.run === 'npm run verify:static');
	assert.equal(checks.env.MW_LINT_FILES, '${{ toJSON(fromJSON(needs.tested.outputs.plan).lint) }}');
	const unit = jobs.ui.steps.find(step => step.run?.includes('scripts/ci/unit.mjs'));
	assert.equal(unit.env.MW_UNIT_FILES, '${{ toJSON(fromJSON(needs.tested.outputs.plan).unit) }}');
	assert.ok(jobs.ui.steps.some(step => step.run === 'npm run build' && step.if === "runner.os == 'Windows' && fromJSON(needs.tested.outputs.plan).build"));
});

test('части Playwright проверяют оба браузера и не затирают результаты друг друга', () => {
	const job = workflow('ci.yml').jobs['ui-e2e'];
	assert.equal(job.strategy['fail-fast'], false);
	const { project, shard } = job.strategy.matrix;
	assert.deepEqual(project, ['chromium', 'webkit']);
	assert.equal(shard, '${{ fromJSON(needs.tested.outputs.plan).groups }}');
	const play = job.steps.find(step => step.run?.includes('npx playwright test'));
	assert.equal(play.env?.MW_E2E_PROJECT, '${{ matrix.project }}');
	assert.equal(play.env?.MW_E2E_LAYOUT_SCREENSHOTS, '${{ vars.MW_E2E_LAYOUT_SCREENSHOTS }}');
	const fixture = job.steps.find(step => step.run?.includes('chmod') && step.run.includes('make_fixture'));
	assert.equal(fixture.if, "contains(fromJSON(matrix.shard.files), 'import.spec.ts')");
	const command = play.run;
	assert.match(command, /(?:^|\s)--shuffle=\d+(?:\s|$)/, 'Для перемешивания файлов нужно фиксированное число');
	assert.ok(command.includes('--project=${{ matrix.project }}'));
	assert.equal(play.env.MW_E2E_FILES, '${{ matrix.shard.files }}');
	assert.ok(!command.includes('--shard='));
	const results = job.steps.find(step => step.uses?.startsWith('actions/upload-artifact@'));
	assert.equal(results.if, 'always()');
	assert.equal(results.with.path, 'apps/ui/test-results');
	for (const axis of ['project', 'shard.number']) assert.ok(results.with.name.includes('matrix.' + axis));
});

test('кеши Cargo для пакетов изолированы от CI и подписания', () => {
	const desktop = workflow('desktop-release.yml').jobs;
	const server = workflow('server-release.yml').jobs;
	const caches = job => (job.steps ?? []).filter(step => step.uses?.startsWith('Swatinem/rust-cache@'));
	const keys = new Set();
	for (const [job, dir] of [[desktop.bundle, 'apps/desktop/src-tauri'], [server.binary, '.']]) {
		const steps = caches(job);
		assert.equal(steps.length, 1);
		const options = steps[0].with;
		assert.equal(options.workspaces, dir);
		assert.equal(options['cache-bin'], false);
		assert.equal(options['cache-workspace-crates'], false);
		assert.ok(!options['cache-all-crates'] && !options['cache-directories']);
		assert.match(options['save-if'], /refs\/heads\/main/);
		assert.match(options['shared-key'], /^release-/);
		keys.add(options['shared-key']);
	}
	assert.equal(keys.size, 2);
	for (const job of Object.values(workflow('ci.yml').jobs)) {
		for (const step of caches(job)) assert.doesNotMatch(step.with?.['shared-key'] ?? '', /^release-/);
	}
	for (const job of [desktop.notes, desktop.sign, ...Object.values(workflow('sign-release.yml').jobs)]) {
		assert.deepEqual(caches(job), []);
	}
});

test('CI проверяет сценарии развёртывания вместе с сервером', () => {
	const { deploy } = workflow('ci.yml').jobs;
	assert.ok(deploy, 'нет задания deploy');
	assert.equal(deploy.needs, 'tested');
	const commands = deploy.steps.map(step => step.run?.trim());
	for (const command of [
		'python3 -I -B deploy/tests/vps.py',
		'python3 deploy/tests/windows.py',
		'sh deploy/tests/config.sh',
		'sh deploy/tests/backup.sh',
		'sh deploy/tests/context.sh'
	]) assert.ok(commands.includes(command), command);
});

test('матрица CI и обе сборки сохраняют Windows и Linux', () => {
	const ci = workflow('ci.yml').jobs;
	for (const name of ['rust', 'desktop', 'ui']) {
		assert.deepEqual(ci[name].strategy.matrix.os, [name === 'desktop' ? 'ubuntu-24.04' : 'ubuntu-latest', 'windows-latest']);
	}
	const desktop = workflow('desktop-release.yml').jobs;
	const server = workflow('server-release.yml').jobs;
	assert.deepEqual(desktop.bundle.strategy.matrix.include.map(i => i.platform).sort(), ['linux-x64', 'windows-x64']);
	assert.deepEqual(server.binary.strategy.matrix.include.map(i => i.platform).sort(), ['linux_x64', 'windows_x64']);
	assert.equal(desktop['server-packages'].uses, './.github/workflows/server-release.yml');
	assert.ok(server.docker);
	assert.ok(server.binary.steps.some(s => s.run?.includes('apps/desktop/scripts/package-server.py')));
	assert.ok(!desktop.draft && !desktop['vps-sign']);
});

test('локальная сборка проверяет тег, поддерживает Intel и Apple Silicon и не получает закрытый ключ', () => {
	const path = fileURLToPath(new URL('build-macos.sh', import.meta.url));
	execFileSync('bash', ['-n', path]);
	const script = readFileSync(path, 'utf8');
	for (const text of ['git rev-parse', 'universal-apple-darwin', 'aarch64-apple-darwin', 'x86_64-apple-darwin',
		'MW_UPDATER_PUBLIC_KEY', 'MW_RELEASE_NOTES_FILE', 'package-server.py', 'verify-macos.sh']) assert.ok(script.includes(text), text);
	assert.doesNotMatch(script, /\$\{?TAURI_SIGNING_PRIVATE_KEY|signer sign|mywork\.key[^.]/);
});

test('упаковщик берёт сервер из временной сборки, проверяет версию и исключает секреты и личные пути', () => {
	const pack = fileURLToPath(new URL('package-server.py', import.meta.url));
	const repo = fileURLToPath(new URL('../../../', import.meta.url));
	const code = String.raw`
import os, shutil, subprocess, sys, tarfile, tempfile, zipfile
from pathlib import Path
src, pack = Path(sys.argv[1]), Path(sys.argv[2])
with tempfile.TemporaryDirectory() as name:
    base = Path(name)
    (base / "docs").mkdir()
    shutil.copy(src / "docs/server-deploy.md", base / "docs")
    shutil.copy(src / "LICENSE", base)
    ui = base / "apps/ui/build"
    (ui / "licenses").mkdir(parents=True)
    (ui / "licenses/README.txt").write_text("ok")
    (ui / "index.html").write_text("<html>")
    binary = base / "local/release/mw-server"
    binary.parent.mkdir(parents=True)
    binary.write_text("#!/bin/sh\necho 'mw-server 0.1.9'\n")
    binary.chmod(0o755)
    def run(version):
        with tempfile.TemporaryDirectory() as stage:
            r = subprocess.run([sys.executable,str(pack)], cwd=base, capture_output=True,
                env=dict(os.environ, PLATFORM="macos_arm64", VERSION=version,
                         RUNNER_TEMP=stage, CARGO_TARGET_DIR=str(base/"local")))
            if r.returncode: return False
            with tarfile.open(Path(stage) / "MyWork-Server_0.1.9_macos_arm64.tar.gz") as tar:
                files = {Path(m.name).as_posix():m for m in tar.getmembers() if m.isfile()}
                assert set(files) == {"mw-server","ui/index.html","ui/licenses/README.txt","README.md","LICENSE"}
                assert files["mw-server"].mode & 0o111
                assert all(not m.uname and not m.gname for m in files.values())
                assert b"MyWork 0.1.9" in tar.extractfile(files["README.md"]).read()
            return True
    assert run("0.1.9")
    assert not run("0.1.8")
    (base / "deploy/windows").mkdir(parents=True)
    for name in ["windows/MyWork.xml","windows/backup.ps1","mywork.service","mywork-backup.service","mywork-backup.timer","backup.sh"]:
        shutil.copy(src / "deploy" / name, base / "deploy" / name)
    shutil.copy(binary, binary.with_suffix(".exe"))
    for platform in ["linux_x64", "windows_x64"]:
        with tempfile.TemporaryDirectory() as stage:
            subprocess.run([sys.executable,str(pack)], cwd=base, check=True,
                env=dict(os.environ, PLATFORM=platform, VERSION="0.1.9", RUNNER_TEMP=stage, CARGO_TARGET_DIR=str(base/"local")))
            prefix = Path(stage) / ("MyWork-Server_0.1.9_" + platform)
            if platform == "windows_x64":
                with zipfile.ZipFile(str(prefix)+".zip") as z:
                    assert {"MyWork.xml","backup.ps1","mw-server.exe","ui/index.html","ui/licenses/README.txt"} <= set(z.namelist())
                    assert b"MyWork 0.1.9" in z.read("README.md")
            else:
                with tarfile.open(str(prefix)+".tar.gz") as tar:
                    names = {Path(m.name).as_posix() for m in tar.getmembers() if m.isfile()}
                    assert {"mw-server","deploy/mywork.service","deploy/backup.sh","ui/index.html","ui/licenses/README.txt"} <= names
                    assert b"MyWork 0.1.9" in tar.extractfile("./README.md").read()
    (ui / ".env").write_text("example")
    assert not run("0.1.9")
`;
	execFileSync('python3', ['-c', code, repo, pack]);
});

test('один Linux-процесс подписи на main разделяет токен и ключ и отдаёт только подписи', () => {
	const config = workflow('sign-release.yml');
	assert.deepEqual(Object.keys(config.on ?? config.true), ['workflow_dispatch']);
	assert.deepEqual(Object.keys(config.jobs), ['sign']);
	const job = config.jobs.sign;
	assert.equal(job['runs-on'], 'ubuntu-24.04');
	assert.equal(job.environment, 'desktop-updates');
	assert.ok(job.if.includes("github.repository == 'Scryptor/MyWork2'"));
	assert.ok(job.if.includes("github.ref == 'refs/heads/main'"));
	assert.equal(config.concurrency.group, 'desktop-updates');
	assert.equal(job.steps.find(s => s.uses?.startsWith('actions/checkout@')).with['persist-credentials'], false);
	const verify = job.steps.findIndex(s => s.run?.endsWith('sign-release.mjs verify'));
	const sign = job.steps.findIndex(s => s.run?.endsWith('sign-release.mjs sign'));
	assert.ok(sign > verify && verify > 0);
	assert.ok(job.steps[verify].env.GH_TOKEN);
	assert.equal(job.steps[sign].env.GH_TOKEN, undefined);
	assert.equal(job.env?.GH_TOKEN, undefined);
	assert.equal(config.env?.GH_TOKEN, undefined);
	assert.ok(job.steps[sign].env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD);
	assert.ok(job.steps[sign].env.TAURI_SIGNING_PRIVATE_KEY);
	for (const [i, step] of job.steps.entries()) {
		if (i !== sign) assert.ok(!JSON.stringify(step).includes('secrets.'));
		assert.doesNotMatch(step.run ?? '', /inputs[.]/);
	}
	const uploads = job.steps.filter(s => s.uses?.startsWith('actions/upload-artifact@'));
	assert.equal(uploads.length, 1);
	assert.equal(uploads[0].with.name, 'mywork-release-signatures');
	assert.equal(uploads[0].with.path, '${{ runner.temp }}/mywork-sign/signatures.json');
});

test('обновление Mac не переносит имя разработчика и атрибуты его файловой системы', () => {
	const build = readFileSync(new URL('build-macos.sh', import.meta.url), 'utf8');
	const verify = readFileSync(new URL('verify-macos.sh', import.meta.url), 'utf8');
	execFileSync('bash', ['-n', fileURLToPath(new URL('verify-macos.sh', import.meta.url))]);
	assert.ok(build.includes('--uid 0 --gid 0 --uname root --gname wheel'));
	assert.ok(build.includes('--no-xattrs'));
	assert.ok(verify.includes('pax_headers') && verify.includes('member.uname'));
});

test('проверка Mac не заменяет готовую опись', t => {
	const verify = readFileSync(new URL('verify-macos.sh', import.meta.url), 'utf8');
	assert.match(verify, /\bcmp\b/);
	assert.doesNotMatch(verify, />\s*"\$work\/mac\.sha256"/);
	const build = readFileSync(new URL('build-macos.sh', import.meta.url), 'utf8');
	assert.ok(build.includes('tools=$(git rev-parse HEAD)') && build.includes('"$tools" > "$work/tools"'));
	assert.ok(build.indexOf('tools=$(git rev-parse HEAD)') < build.indexOf('cd "$work/source"'));

	// Выполняем только запись описи, без монтирования образа и запуска программы.
	const start = verify.indexOf('sums=$(mktemp ');
	assert.ok(start > 0);
	const dir = mkdtempSync(join(tmpdir(), 'mac-checksums-'));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	mkdirSync(join(dir, 'mac'));
	const run = () => execFileSync('bash', ['-euc', 'work=$1\ncheck=$1\n' + verify.slice(start), 'verify', dir], { stdio: 'pipe' });
	const file = join(dir, 'mac', '02-example.dmg');
	const receipt = join(dir, 'mac.sha256');
	writeFileSync(file, 'первый комплект');
	run();
	const saved = readFileSync(receipt, 'utf8');
	assert.match(saved, /^[a-f0-9]{64}  \.\/02-example\.dmg\n$/);
	run();
	writeFileSync(file, 'другой комплект');
	assert.throws(run, /опись/);
	assert.equal(readFileSync(receipt, 'utf8'), saved);
});

test('для предрелиза macOS получает три числа, права запуска проверены на обеих копиях', () => {
	const build = readFileSync(new URL('build-macos.sh', import.meta.url), 'utf8');
	const verify = readFileSync(new URL('verify-macos.sh', import.meta.url), 'utf8');
	assert.ok(build.includes('plutil -replace CFBundleShortVersionString -string "${version%%-*}"'));
	assert.ok(verify.includes('test -x "$app/Contents/MacOS/mw-desktop"'));
	assert.doesNotMatch(verify, /^\s*python3 (?!-I )/m);
});

test('при быстрой сборке Mac Rust подменяет пути ещё до компиляции и сервер берёт arm64 из той же папки', () => {
	const build = readFileSync(new URL('build-macos.sh', import.meta.url), 'utf8');
	const verify = readFileSync(new URL('verify-macos.sh', import.meta.url), 'utf8');
	assert.ok(build.includes('--remap-path-prefix='));
	const flags = build.indexOf('export CARGO_ENCODED_RUSTFLAGS');
	assert.ok(flags >= 0 && flags < build.indexOf('npm run tauri build'));
	assert.ok(build.includes('cargo build --locked --release --target aarch64-apple-darwin'));
	assert.ok(build.includes('CARGO_TARGET_DIR="$CARGO_TARGET_DIR/aarch64-apple-darwin"'));
	assert.ok(verify.includes('check_build_paths('));
});

test('каждый workflow ограничивает токен и закрепляет сторонние действия', () => {
	for (const file of readdirSync(root).filter(name => /\.ya?ml$/.test(name))) {
		const { jobs, permissions } = workflow(file);
		assert.ok(permissions, file);
		if (file === 'ci.yml') assert.deepEqual(permissions, { contents: 'read' });
		for (const job of Object.values(jobs)) {
			for (const { uses } of [job, ...(job.steps ?? [])]) {
				if (!uses || uses.startsWith('actions/') || uses.startsWith('./')) continue;
				assert.match(uses, /@[a-f0-9]{40}$/, file + ' / ' + uses);
			}
		}
	}
});

test('ключ обновлений доступен только заданиям подписи', () => {
	const { bundle, sign } = workflow('desktop-release.yml').jobs;
	assert.doesNotMatch(JSON.stringify(bundle), /secrets\.|desktop-updates/);
	assert.equal(bundle.environment, 'desktop-unsigned');
	assert.equal(sign.environment, 'desktop-updates');
	assert.deepEqual(sign.needs, ['notes','bundle']);
	assert.equal(sign.name, '${{ matrix.platform }}');
	assert.equal(sign['runs-on'], 'ubuntu-24.04');
	assert.match(sign.if, /inputs\.mode == 'draft'/);
	assert.match(sign.if, /github\.repository == 'Scryptor\/MyWork2'/);
	assert.match(sign.if, /refs\/heads\/main/);
	assert.deepEqual(sign.strategy.matrix.platform.slice().sort(), ['linux-x64','windows-x64']);
	const stage = bundle.steps.find(s => s.id === 'stage');
	assert.match(stage.run, /update-release\.mjs stage/);
	for (const platform of sign.strategy.matrix.platform) {
		assert.equal(bundle.outputs[platform], '${{ steps.stage.outputs.' + platform + ' }}');
	}
	const signStep = sign.steps.find(s => s.run?.includes('update-release.mjs sign'));
	assert.match(signStep.name, /подписать/);
	assert.equal(signStep.env.PACKAGE_SUMS, '${{ needs.bundle.outputs[matrix.platform] }}');
	assert.ok(signStep.env.TAURI_SIGNING_PRIVATE_KEY && signStep.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD);
	const unsigned = 'mywork-unsigned-${{ matrix.platform }}';
	assert.ok(bundle.steps.some(s => s.with?.name === unsigned && s.with['retention-days'] === 7));
	assert.ok(sign.steps.some(s => s.uses?.startsWith('actions/download-artifact@') && s.with.name === unsigned));
	assert.ok(sign.steps.some(s => s.uses?.startsWith('actions/upload-artifact@') && s.with.name === 'mywork-${{ matrix.platform }}'));
	for (const file of readdirSync(root).filter(name => /\.ya?ml$/.test(name))) {
		for (const job of Object.values(workflow(file).jobs)) {
			if (!JSON.stringify(job).includes('TAURI_SIGNING_PRIVATE_KEY')) continue;
			assert.equal(job.environment, 'desktop-updates');
			assert.doesNotMatch(JSON.stringify(job.env ?? {}), /TAURI_SIGNING_PRIVATE_KEY|GH_TOKEN/);
			for (const step of job.steps) {
				assert.doesNotMatch(step.run ?? '', /\bcargo\b|tauri\s+(?:build|bundle)|npm run build|npm ci(?!\s+--ignore-scripts)/);
				if (JSON.stringify(step).includes('TAURI_SIGNING_PRIVATE_KEY')) {
					assert.doesNotMatch(JSON.stringify(step), /GH_TOKEN/);
				}
			}
		}
	}
});

test('сборки Windows, Linux и Mac получают проверенный архив диагностики до запуска Tauri', () => {
	const { steps } = workflow('desktop-release.yml').jobs.bundle;
	const prepare = steps.findIndex(s => s.run?.includes('diagnostics-kit.mjs'));
	assert.ok(prepare >= 0);
	assert.ok(!steps[prepare].if, 'архив нужен для каждого установщика');
	const builds = steps.filter(s => s.run?.includes('npm run tauri build'));
	assert.ok(builds.some(s => s.run.includes('--bundles')));
	assert.ok(builds.some(s => s.run.includes('--no-bundle')));
	for (const step of builds) assert.ok(steps.indexOf(step) > prepare);
	const mac = readFileSync(new URL('build-macos.sh', import.meta.url), 'utf8');
	assert.match(mac, /export MW_DIAGNOSTICS_ZIP=.*\nnode "\$scripts\/diagnostics-kit\.mjs" "\$MW_DIAGNOSTICS_ZIP"/);
	assert.ok(mac.indexOf('diagnostics-kit.mjs') < mac.indexOf('npm run tauri build'));
});

test('сборка с заметками выпуска не допускает отсутствия комплекта диагностики', () => {
	const build = readFileSync(new URL('../src-tauri/build.rs', import.meta.url), 'utf8');
	const source = build.slice(build.indexOf('fn diagnostics_zip('), build.indexOf('fn main('));
	assert.match(source, /else if std::env::var_os\("MW_RELEASE_NOTES_FILE"\)\.is_some\(\)\s*\{\s*panic!\("[^"]*MW_DIAGNOSTICS_ZIP/);
});
