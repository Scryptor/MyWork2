import type { Client } from '$api/Client';

type Listener = (client: Client) => void;
const listeners = new Set<Listener>();

/** Справочник может оставаться открытым под формой приёма. */
export function emitClientChanged(client: Client): void {
	for (const listener of listeners) listener(client);
}

export function onClientChanged(listener: Listener): () => void {
	listeners.add(listener);
	return () => void listeners.delete(listener);
}
