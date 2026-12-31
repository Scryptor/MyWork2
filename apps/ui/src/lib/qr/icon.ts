/** Проверяем сигнатуру до вызова декодера. Расширение и MIME у файла можно поменять. */
async function supported(file: File) {
	const bytes = new Uint8Array(await file.slice(0, 12).arrayBuffer());
	const header = String.fromCharCode(...bytes);
	return (
		header.startsWith('\x89PNG\r\n\x1a\n') ||
		header.startsWith('\xff\xd8\xff') ||
		(header.startsWith('RIFF') && header.slice(8) === 'WEBP')
	);
}

/** После наложения на белую подложку нужен хотя бы один видимый пиксель. */
export function visibleOnWhite(data: Uint8ClampedArray) {
	for (let i = 0; i < data.length; i += 4) {
		const darkest = Math.min(data[i]!, data[i + 1]!, data[i + 2]!);
		if (Math.round(((255 - darkest) * data[i + 3]!) / 255) > 0) return true;
	}
	return false;
}

/** В шаблон попадает только уменьшенное изображение без данных исходного файла. */
export async function readIcon(file: File): Promise<string> {
	if (file.size > 5 * 1024 * 1024) throw new Error('Выберите файл размером до 5 МБ.');
	const unreadable = 'Не удалось прочитать изображение. Выберите PNG, JPEG или WebP.';
	let image: ImageBitmap;
	try {
		if (!(await supported(file))) throw new Error(unreadable);
		image = await createImageBitmap(file);
	} catch {
		throw new Error(unreadable);
	}
	try {
		const canvas = document.createElement('canvas');
		const scale = Math.min(1, 96 / Math.max(image.width, image.height));
		canvas.width = Math.max(1, Math.round(image.width * scale));
		canvas.height = Math.max(1, Math.round(image.height * scale));
		const ctx = canvas.getContext('2d');
		if (!ctx) throw new Error(unreadable);
		ctx.imageSmoothingQuality = 'high';
		ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
		const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
		if (!visibleOnWhite(data))
			throw new Error('На белом фоне рисунок не виден. Выберите другой файл.');
		const png = canvas.toDataURL('image/png').split(',')[1];
		if (!png || png.length > 65536) throw new Error(unreadable);
		return 'png:' + png;
	} finally {
		image.close();
	}
}
