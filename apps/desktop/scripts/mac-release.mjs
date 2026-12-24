// Локальная сборка и заполнение черновика с доверенного Mac. Публикация выполняется отдельно.
import { execFileSync } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as github from './release-github.mjs';
import { check, fingerprint, serverFiles } from './release-inputs.mjs';
import { assemble, localMac, syncDraft, verifySignatures } from './release-files.mjs';
import { formats, repository } from './update-release.mjs';

async function downloadPackages(api, input, entries, cache, root) {
	const { version, run } = input;
	const get = (name, names, target = name) =>
		api.unpack(run, entries, name, names, cache, join(root, target));
	for (const platform of ['windows-x64', 'linux-x64']) {
		const files = formats(version)[platform].flatMap(item => {
			const name = item.number + '-' + item.name;
			return item.signature ? [name, name + '.sig'] : [name];
		});
		await get('mywork-' + platform, files);
	}
	const [windows, linux] = serverFiles(version);
	await get('mywork-server-windows_x64', [windows.name.slice(3)]);
	await get('mywork-server-linux_x64', [linux.name.slice(3)]);
	await get('mywork-server-docker-amd64', ['MyWork-Server_' + version + '_docker_amd64.tar.gz',
		'postgres-image.txt'], 'mywork-vps');
}

function compileMac(tag, number, work, publicKey) {
	const script = fileURLToPath(new URL('build-macos.sh', import.meta.url));
	execFileSync('/bin/bash', [script, tag, String(number), work], {
		stdio: 'inherit', env: { ...process.env, MW_UPDATER_PUBLIC_KEY: publicKey }
	});
}

function checkBuildTools(work, head, verify) {
	const file = join(work, 'tools');
	check(existsSync(file), 'Неизвестны инструменты сборки. Соберите комплект Mac заново');
	verify(readFileSync(file, 'utf8').trim(), head);
}

export async function buildLocally(input, parent = tmpdir(), compile = compileMac, sameTools = github.sameTools) {
	const { tag, build, publicKey, run } = input;
	const work = resolve(parent, 'mywork-macos-' + github.id(build));
	const reused = existsSync(work);
	if (reused) {
		const stat = lstatSync(work);
		check(stat.isDirectory() && stat.uid === process.getuid() && !(stat.mode & 0o022),
			'Рабочая папка не принадлежит текущему пользователю или доступна для чужой записи');
		check(existsSync(join(work, 'mac.sha256')),
			'Сборка уже идёт или прервалась. Проверьте журнал и сохранённые файлы в ' + work);
	} else {
		console.log('Mac ' + tag + ', сборка № ' + run.run_number + ', ID ' + build + '\n' + work);
		compile(tag, run.run_number, work, publicKey);
		// verify-macos.sh уже сверил комплект и посчитал суммы.
		check(readFileSync(join(work, 'commit'), 'utf8').trim() === input.sha &&
			lstatSync(join(work, 'mac.sha256')).size > 0, 'Сборка не завершена или изменился тег');
	}
	checkBuildTools(work, input.tools, sameTools);
	if (reused) await localMac(input, work);
	const quoted = "'" + work.replaceAll("'", "'\\''") + "'";
	return { work, reused, command: 'node apps/desktop/scripts/mac-release.mjs stage ' + tag + ' ' + build + ' ' + quoted };
}

export async function runRelease(args, api = github) {
	const [mode, tag, build, directory, sign] = args;
	check((mode === 'stage' && args.length === 4) || (mode === 'complete' && args.length === 5),
		'Укажите stage <тег> <ID сборки> <папка Mac> или complete <тег> <ID сборки> <папка Mac> <ID подписи>');
	const number = mode === 'complete' ? github.id(sign) : null;
	const work = resolve(directory);
	const input = api.localContext(tag, github.id(build));
	checkBuildTools(work, input.tools, api.sameTools);
	const mac = await localMac(input, work);
	const draft = api.findDraft(input);
	const entries = api.artifacts(input.run);
	const root = mkdtempSync(join(work, mode + '-'));
	await api.verifyNotes(input, entries, root);
	const read = () => api.getDraft(input, draft.id);
	const upload = file => api.upload(draft.id, file);

	if (mode === 'stage') {
		const staged = await syncDraft(input, draft.id, mac, read, upload);
		const sum = fingerprint(input, staged);
		const command = 'gh workflow run sign-release.yml --repo ' + repository + ' --ref main -f tag=' +
			tag + ' -f build=' + input.build + ' -f draft=' + draft.id + ' -f fingerprint=' + sum;
		return { draft: staged, fingerprint: sum, command };
	}

	const run = api.getSigningRun(input, number);
	const cache = join(work, 'artifacts');
	mkdirSync(cache, { recursive: true });
	const signatures = join(root, 'signatures');
	await api.unpack(run, api.artifacts(run), 'mywork-release-signatures', ['signatures.json'], cache, signatures);
	const signed = JSON.parse(readFileSync(join(signatures, 'signatures.json'), 'utf8'));
	const checkedDraft = () => {
		const current = read();
		verifySignatures(input, current, signed, number);
		return current;
	};
	checkedDraft();
	await downloadPackages(api, input, entries, cache, root);
	const files = await assemble(input, mac, signed, root, api.kit);
	const complete = await syncDraft(input, draft.id, files, checkedDraft, upload);
	return { draft: complete, root };
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
	const args = process.argv.slice(2);
	if (args[0] === 'build') {
		check(process.platform === 'darwin' && process.arch === 'arm64' && [2, 3].includes(args.length),
			'Укажите build <тег> [ID запуска] на Mac с Apple Silicon');
		const result = await buildLocally(github.macBuildInput(args[1], args[2]));
		console.log((result.reused ? 'Использован готовый комплект' : 'Сборка завершена') + '\n' + join(result.work, 'mac'));
		console.log('После проверки установки и готовности исходной сборки\n' + result.command);
	} else {
		await transfer(args);
	}
}

async function transfer(args) {
	const result = await runRelease(args);
	if (result.command) {
		console.log('Проверены три файла Mac. Команда для подписи на Linux\n' + result.command);
	} else {
		console.log('Черновик ' + result.draft.id + ' проверен, файлов ' + result.draft.assets.length +
			'. Публикация выполняется отдельно.\n' + join(result.root, 'files'));
	}
}
