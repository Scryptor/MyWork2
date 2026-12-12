import { afterEach, describe, expect, it, vi } from 'vitest';
import { readCamera } from './camera.js';

afterEach(() => {
	vi.unstubAllGlobals();
	vi.useRealTimers();
});

function setup(getUserMedia?: () => Promise<MediaStream>) {
	vi.useFakeTimers();
	vi.stubGlobal('navigator', { mediaDevices: getUserMedia && { getUserMedia } });
	const video = document.createElement('video');
	Object.defineProperties(video, {
		readyState: { value: 4 },
		videoWidth: { value: 1280 },
		videoHeight: { value: 720 }
	});
	const result = vi.fn();
	const error = vi.fn();
	const decode = vi.fn().mockReturnValueOnce(null).mockReturnValue('B-2-4');
	const stop = readCamera(video, result, error, async () => decode);
	return { result, error, stop, video, decode };
}

describe('Задняя камера сканера', () => {
	it('после первого совпадения освобождает камеру и не выдаёт повторных кадров', async () => {
		const stopTrack = vi.fn();
		const getUserMedia = vi.fn().mockResolvedValue({ getTracks: () => [{ stop: stopTrack }] });
		const { video, result, error, decode, stop } = setup(getUserMedia);
		await vi.advanceTimersByTimeAsync(2000);
		expect(getUserMedia).toHaveBeenCalledWith({
			video: expect.objectContaining({ facingMode: { ideal: 'environment' } }),
			audio: false
		});
		expect(decode).toHaveBeenCalledTimes(2);
		expect(result).toHaveBeenCalledWith('B-2-4');
		expect(result).toHaveBeenCalledTimes(1);
		expect(error).not.toHaveBeenCalled();
		expect(video.srcObject).toBeNull();
		stop();
		expect(stopTrack).toHaveBeenCalledTimes(1);
	});

	it('закрытый сканер останавливает и запоздавший поток', async () => {
		const stopTrack = vi.fn();
		const { stop, result, error } = setup(
			vi.fn().mockResolvedValue({ getTracks: () => [{ stop: stopTrack }] })
		);
		stop();
		await vi.advanceTimersByTimeAsync(500);
		expect(stopTrack).toHaveBeenCalledTimes(1);
		expect(result).not.toHaveBeenCalled();
		expect(error).not.toHaveBeenCalled();
	});

	it('при отказе или отсутствии камеры предлагает ручной ввод', async () => {
		const denied = setup(vi.fn().mockRejectedValue(new DOMException('', 'NotAllowedError')));
		await vi.advanceTimersByTimeAsync(1);
		expect(denied.error).toHaveBeenCalledWith(expect.stringMatching(/Разрешите.*вручную/));
		const absent = setup();
		await vi.advanceTimersByTimeAsync(1);
		expect(absent.error).toHaveBeenCalledWith(expect.stringMatching(/недоступна.*вручную/));
	});
});
