function f() {
	using a = r;
	try {
		return 1;
	} finally {
		print("f");
	}
}
f();
