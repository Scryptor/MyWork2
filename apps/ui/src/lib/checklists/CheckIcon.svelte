<script module lang="ts">
	import Aperture from '@lucide/svelte/icons/aperture';
	import AudioLines from '@lucide/svelte/icons/audio-lines';
	import BatteryCharging from '@lucide/svelte/icons/battery-charging';
	import BatteryMedium from '@lucide/svelte/icons/battery-medium';
	import Bluetooth from '@lucide/svelte/icons/bluetooth';
	import Box from '@lucide/svelte/icons/box';
	import Cable from '@lucide/svelte/icons/cable';
	import Camera from '@lucide/svelte/icons/camera';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import CircuitBoard from '@lucide/svelte/icons/circuit-board';
	import Disc from '@lucide/svelte/icons/disc';
	import Ear from '@lucide/svelte/icons/ear';
	import Earbuds from '@lucide/svelte/icons/earbuds';
	import Fan from '@lucide/svelte/icons/fan';
	import Flashlight from '@lucide/svelte/icons/flashlight';
	import Gamepad2 from '@lucide/svelte/icons/gamepad-2';
	import HardDrive from '@lucide/svelte/icons/hard-drive';
	import Headphones from '@lucide/svelte/icons/headphones';
	import HeartPulse from '@lucide/svelte/icons/heart-pulse';
	import Keyboard from '@lucide/svelte/icons/keyboard';
	import Laptop from '@lucide/svelte/icons/laptop';
	import LocateFixed from '@lucide/svelte/icons/locate-fixed';
	import MemoryStick from '@lucide/svelte/icons/memory-stick';
	import Mic from '@lucide/svelte/icons/mic';
	import Monitor from '@lucide/svelte/icons/monitor';
	import MonitorPlay from '@lucide/svelte/icons/monitor-play';
	import Nfc from '@lucide/svelte/icons/nfc';
	import Package from '@lucide/svelte/icons/package';
	import PenTool from '@lucide/svelte/icons/pen-tool';
	import Plug from '@lucide/svelte/icons/plug';
	import Pointer from '@lucide/svelte/icons/pointer';
	import Power from '@lucide/svelte/icons/power';
	import RotateCw from '@lucide/svelte/icons/rotate-cw';
	import Scan from '@lucide/svelte/icons/scan';
	import ScanFace from '@lucide/svelte/icons/scan-face';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import Signal from '@lucide/svelte/icons/signal';
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Sun from '@lucide/svelte/icons/sun';
	import SwitchCamera from '@lucide/svelte/icons/switch-camera';
	import ToggleLeft from '@lucide/svelte/icons/toggle-left';
	import Touchpad from '@lucide/svelte/icons/touchpad';
	import Tv from '@lucide/svelte/icons/tv';
	import Vibrate from '@lucide/svelte/icons/vibrate';
	import Video from '@lucide/svelte/icons/video';
	import Volume2 from '@lucide/svelte/icons/volume-2';
	import Watch from '@lucide/svelte/icons/watch';
	import Webcam from '@lucide/svelte/icons/webcam';
	import Wifi from '@lucide/svelte/icons/wifi';
	import Zap from '@lucide/svelte/icons/zap';
	import { portShapes } from './ports.js';
	const functions = new Map<string, typeof CircleCheck>([
		['body', Box],
		['glass', Smartphone],
		['buttons', ToggleLeft],
		['hinges', Laptop],
		['strap', Watch],
		['seals', ShieldCheck],
		['kit', Package],
		['power', Power],
		['charge', BatteryCharging],
		['battery', BatteryMedium],
		['wireless', Zap],
		['adapter', Plug],
		['case', Earbuds],
		['screen', Monitor],
		['touch', Pointer],
		['keyboard', Keyboard],
		['touchpad', Touchpad],
		['stylus', PenTool],
		['biometric', ScanFace],
		['controller', Gamepad2],
		['remote', Tv],
		['speakers', Volume2],
		['earpiece', Ear],
		['mic', Mic],
		['vibration', Vibrate],
		['left', Headphones],
		['right', Headphones],
		['anc', AudioLines],
		['rear', Camera],
		['front', SwitchCamera],
		['flash', Flashlight],
		['webcam', Webcam],
		['lens', Aperture],
		['record', Video],
		['data', Cable],
		['wifi', Wifi],
		['bluetooth', Bluetooth],
		['cell', Signal],
		['nfc', Nfc],
		['gps', LocateFixed],
		['proximity', Scan],
		['rotation', RotateCw],
		['light', Sun],
		['pulse', HeartPulse],
		['boot', MonitorPlay],
		['drive', HardDrive],
		['memory', MemoryStick],
		['cooling', Fan],
		['gpu', CircuitBoard],
		['optical', Disc],
		['custom', CircleCheck]
	]);
</script>

<script lang="ts">
	let { icon, size = 20 }: { icon: string; size?: number } = $props();
	const path = $derived(portShapes.get(icon));
	const Icon = $derived(functions.get(icon) ?? CircleCheck);
</script>

{#if path}
	<svg
		class="lucide"
		width={size}
		height={size}
		viewBox="0 0 24 24"
		fill="none"
		stroke="currentColor"
		stroke-linejoin="round"
		stroke-linecap="round"
		aria-hidden="true"
	>
		<path d={path} />
	</svg>
{:else}
	<Icon {size} aria-hidden="true" />
{/if}
