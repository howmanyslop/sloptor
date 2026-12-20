declare const part: Part;
declare const connection: RBXScriptConnection;
declare const maybe: BasePart | undefined;
class C {
	[Symbol.dispose]() {}
}
const c = new C();
part[Symbol.dispose]();
connection[Symbol.dispose]();
maybe?.[Symbol.dispose]();
c[Symbol.dispose]();
