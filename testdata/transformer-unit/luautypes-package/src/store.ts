export interface Store<T> {
	load(state: Partial<T>): void;
}
