function f() {
	let i = 0;
	for (using a = r, b = r; i < 3; i++) {
		if (i === 1) {
			return () => a;
		}
		print(b);
	}
}
f();
