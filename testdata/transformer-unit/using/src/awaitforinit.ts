async function f() {
	for (await using x = r; ; ) {
		print(x);
		break;
	}
}
f();
