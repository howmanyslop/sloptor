function f(...args: Array<Disposable>) {
	for (using x of args) {
		print(x);
	}
}
f(r, r);
