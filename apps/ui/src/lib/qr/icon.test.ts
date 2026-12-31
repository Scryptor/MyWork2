// @vitest-environment node
import { expect, it } from 'vitest';
import { visibleOnWhite } from './icon.js';

it.each([
	[[0, 0, 0, 0], false],
	[[255, 255, 255, 255], false],
	[[255, 255, 254, 1], false],
	[[255, 255, 255, 255, 255, 255, 0, 128], true]
] as const)('видимость значка на белой подложке %j', (rgba, visible) => {
	expect(visibleOnWhite(new Uint8ClampedArray(rgba))).toBe(visible);
});
