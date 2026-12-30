import type { Store } from "../store";

export function user<T>(store: Store<T>, state: Readonly<T>): void {
	store.load(state);
}
