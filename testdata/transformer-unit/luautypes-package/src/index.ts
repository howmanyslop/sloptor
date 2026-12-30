import type { Store } from "./store";

export function root<T>(store: Store<T>, keys: Pick<T, keyof T>): Required<T> | undefined {
	store.load(keys);
	return undefined;
}
