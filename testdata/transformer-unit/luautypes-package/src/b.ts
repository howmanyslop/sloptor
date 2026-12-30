import type { Store } from "./store";

export function b<T>(store: Store<T>, state: Partial<T>): void {
	store.load(state);
}
