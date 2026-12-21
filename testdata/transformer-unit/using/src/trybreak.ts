function f() {
	try {
		for (const i of [1]) {
			try {
				break;
			} finally {
				print(i);
			}
		}
	} finally {
		print(0);
	}
}
f();
