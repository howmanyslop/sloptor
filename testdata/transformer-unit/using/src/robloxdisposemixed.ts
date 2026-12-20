declare const part: Part;
declare const connection: RBXScriptConnection;
class C {
	[Symbol.dispose]() {}
}
declare const either: Part | RBXScriptConnection;
declare const partOrC: Part | C;
declare const both: Part & Disposable;
either[Symbol.dispose]();
partOrC[Symbol.dispose]();
both[Symbol.dispose]();
const f = part[Symbol.dispose];
declare const none: [];
connection[Symbol.dispose](...none);
print(f);
