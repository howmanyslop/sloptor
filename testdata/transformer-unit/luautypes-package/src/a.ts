import type { Store } from "./store";

export function a<T>(store: Store<T>, state: Partial<T>): void {
	store.load(state);
}
