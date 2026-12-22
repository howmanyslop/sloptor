// A call to a `private` method names the class and passes the typed receiver.
export class Counter<T extends defined> {
	private static total = 0;
	private count = 0;

	public static bump(): number {
		return this.add(1) + Counter.add(2);
	}

	public merge(other: Counter<T>, value: T): number {
		const [size, last] = this.pair(value);
		print(size, last);
		return this.increment(1) + other["increment"](2);
	}

	private static add(by: number): number {
		this.total += by;
		return this.total;
	}

	private increment(by: number): number {
		this.count += by;
		return this.count;
	}

	private pair(value: T): LuaTuple<[number, T]> {
		return $tuple(this.count, value);
	}
}
