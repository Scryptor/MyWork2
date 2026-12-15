// Из корня репозитория на доверенном Mac. Назначение обеих команд — только черновик.
import { mkdirSync, mkdtempSync, readFileSync } from 'node:fs';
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

export async function runRelease(args, api = github) {
	const [mode, tag, build, directory, sign] = args;
	check((mode === 'stage' && args.length === 4) || (mode === 'complete' && args.length === 5),
		'Укажите stage <тег> <ID сборки> <папка Mac> или complete <тег> <ID сборки> <папка Mac> <ID подписи>');
	const number = mode === 'complete' ? github.id(sign) : null;
	const work = resolve(directory);
	const input = api.localContext(tag, github.id(build));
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
	const files = await assemble(input, mac, signed, root);
	const complete = await syncDraft(input, draft.id, files, checkedDraft, upload);
	return { draft: complete, root };
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
	const result = await runRelease(process.argv.slice(2));
	if (result.command) {
		console.log('Проверены три файла Mac. Команда для подписи на Linux\n' + result.command);
	} else {
		console.log('Черновик ' + result.draft.id + ' проверен, файлов ' + result.draft.assets.length +
			'. Публикация выполняется отдельно.\n' + join(result.root, 'files'));
	}
}
