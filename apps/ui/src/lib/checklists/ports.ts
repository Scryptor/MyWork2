/** Вид гнезда спереди. Силуэты упрощены для маленьких значков в списке. */
export const portShapes = new Map<string, string>([
	['custom-port', 'M3 5h18v14H3z M7 10v4m5-4v4m5-4v4'],
	['usb-a', 'M2 6.5h20v11H2z M5 10h14 M7 13v1m3-1v1m4-1v1m3-1v1'],
	['usb-c', 'M7 7h10a5 5 0 0 1 0 10H7A5 5 0 0 1 7 7Z M7 12h10'],
	['micro-usb', 'M5 8h14l3 4v4H2v-4z M7 13h10'],
	['mini-usb', 'M3 6h18v5l-3 2v5H6v-5l-3-2z M8 10h8'],
	['usb-b', 'M8 4h8l4 4v12H4V8Z M8 10h8v4H8z'],
	['lightning', 'M6 8h12a4 4 0 1 1 0 8H6a4 4 0 1 1 0-8z M7.5 14v-2m3 2v-2m3 2v-2m3 2v-2'],
	['thunderbolt', 'M16 7h1a5 5 0 1 1 0 10m-9 0H7A5 5 0 0 1 7 7 M14 3l-5 9h6l-5 9'],
	['hdmi', 'M2 6h20v8l-3 2v2H5v-2l-3-2z M6 11h12'],
	['mini-hdmi', 'M3 7h18v6l-4 4H7l-4-4z M7 11h10'],
	['micro-hdmi', 'M5 7h14v4l2 2v4H3v-4l2-2z M8 13h8'],
	['displayport', 'M2 6h20v12H6l-4-4z M6 12h12'],
	['mini-dp', 'M5 5h14v14H5z M9 10h6v4H9z'],
	['vga', 'M2 7h20l-3 10H5z M7 10.5h.1m3.3 0h.1m3.3 0h.1m3.3 0h.1M9 13.5h.1m3 0h.1m3 0h.1'],
	['dvi', 'M2 6h20v12H2z M5 12h3 M11 10h.1m3.5 0h.1m3.5 0h.1M11 14h.1m3.5 0h.1m3.5 0h.1'],
	['rj45', 'M3 19V9h3V6h3V4h6v2h3v3h3v10z M7.5 15v4m3-4v4m3-4v4m3-4v4'],
	['jack', 'M4 12a8 8 0 1 0 16 0 8 8 0 1 0-16 0 M8 12a4 4 0 1 0 8 0 4 4 0 1 0-8 0'],
	[
		'rca',
		'M2 12a4.5 4.5 0 1 0 9 0 4.5 4.5 0 1 0-9 0 M13 12a4.5 4.5 0 1 0 9 0 4.5 4.5 0 1 0-9 0 M6.5 12h.1M17.5 12h.1'
	],
	['toslink', 'M4 20V8l4-4h8l4 4v12z M8 11h8v5H8z'],
	[
		'antenna',
		'M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0 M5 12a7 7 0 1 0 14 0 7 7 0 1 0-14 0 M11 12a1 1 0 1 0 2 0 1 1 0 1 0-2 0'
	],
	['sd', 'M5 2h10l4 4v16H5v-8h1v-3H5z M8 5v4m3-4v4m3-4v4'],
	['microsd', 'M7 2h10v20H5V12l2-2z M10 5v4m3-4v4'],
	['sim', 'M4 3h11l5 5v13H4z M8 10h8v7H8z M12 10v7m-4-3.5h8'],
	['dc', 'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0 M10 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0'],
	[
		'magsafe',
		'M4 6h16q2 0 2 2v8q0 2-2 2H4q-2 0-2-2V8q0-2 2-2Z M6 12h.1m2.9 0h.1m2.9 0h.1m2.9 0h.1m2.9 0h.1'
	],
	[
		'pogo',
		'M2 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0 M10 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0 M18 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0'
	],
	['iec', 'M3 20V9l5-5h8l5 5v11z M12 8v3 M8 13v3 M16 13v3'],
	['sata', 'M2 7h20v10H2z M6 11v2h12'],
	['m2', 'M2 7h20v10H2z M5 7v5m3-5v5m3-5v5m4-5v10m4-10v5']
]);
