// Общий вход ZXing загружает также модули PDF417 с отдельной лицензией.
import BarcodeFormat from '@zxing/library/esm/core/BarcodeFormat.js';
import BinaryBitmap from '@zxing/library/esm/core/BinaryBitmap.js';
import DecodeHintType from '@zxing/library/esm/core/DecodeHintType.js';
import HybridBinarizer from '@zxing/library/esm/core/common/HybridBinarizer.js';
import MultiFormatOneDReader from '@zxing/library/esm/core/oned/MultiFormatOneDReader.js';
import NotFoundException from '@zxing/library/esm/core/NotFoundException.js';
import RGBLuminanceSource from '@zxing/library/esm/core/RGBLuminanceSource.js';

// Читаем только линейные коды с наклеек. QR со ссылкой на статус рядом с ними пропускаем.
const hints = new Map([
	[
		DecodeHintType.POSSIBLE_FORMATS,
		[BarcodeFormat.UPC_A, BarcodeFormat.EAN_13, BarcodeFormat.CODE_128]
	]
]);
const reader = new MultiFormatOneDReader(hints);

export function decodeLuminance(
	pixels: Uint8ClampedArray | Int32Array,
	width: number,
	height: number
): string | null {
	const source = new RGBLuminanceSource(pixels, width, height);
	try {
		return reader.decode(new BinaryBitmap(new HybridBinarizer(source)), hints).getText();
	} catch (e) {
		if (e instanceof NotFoundException) return null;
		throw e;
	}
}

/** На телефоне обрабатываем только полосу по центру видоискателя, переиспользуем один холст. */
export function createDecoder() {
	const canvas = document.createElement('canvas');
	const ctx = canvas.getContext('2d', { willReadFrequently: true });
	if (!ctx) throw new Error('Canvas 2D');
	return (video: HTMLVideoElement) => {
		const width = Math.min(video.videoWidth, 1280);
		const height = Math.min(video.videoHeight, 240);
		if (canvas.width !== width) canvas.width = width;
		if (canvas.height !== height) canvas.height = height;
		ctx.drawImage(
			video,
			0,
			(video.videoHeight - height) / 2,
			video.videoWidth,
			height,
			0,
			0,
			width,
			height
		);
		const frame = ctx.getImageData(0, 0, width, height);
		// Веса красного и синего у RGBLuminanceSource одинаковы.
		return decodeLuminance(new Int32Array(frame.data.buffer), width, height);
	};
}
