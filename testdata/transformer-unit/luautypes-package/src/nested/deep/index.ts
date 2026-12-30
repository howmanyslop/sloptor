export function deep<T, U>(value: Exclude<T, U>): Exclude<T, U> {
	return value;
}
