export function nested<T, K extends keyof T>(value: T): Omit<T, K> {
	return value;
}
