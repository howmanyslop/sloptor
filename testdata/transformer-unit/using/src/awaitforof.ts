async function f() {
	for (await using x of ars) {
		print(x);
	}
}
f();
