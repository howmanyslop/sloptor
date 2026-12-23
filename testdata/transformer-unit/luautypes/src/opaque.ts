// Types whose value need not be a table: interfaces over userdata or a function,
// callables with members, `object`, and types every value satisfies. The calls in
// `uses` pass such values, so the analyzer rejects a spelling that is too narrow.
// `tests/analyze.rs` adds calls that must fail to this file.
declare const hidden: unique symbol;

export interface Rig extends Part {
	Extra: number;
}

export interface DeepRig extends Rig {
	Deep: string;
}

export interface Slot<T> extends Part {
	Value: T;
}

export interface NumberSlot extends Slot<number> {
	Count: number;
}

export type TaggedPart = Part & { Tag: string };

export interface Combined extends TaggedPart {
	Extra: number;
}

export interface Spot extends Vector3 {
	Label: string;
}

export interface Link extends RBXScriptConnection {
	Label: string;
}

export interface Hit extends RaycastResult {
	Label: string;
}

export interface Hit {
	Note: string;
}

export interface Path extends CatalogSearchParams {
	Label: string;
}

export interface Callable {
	(x: number): number;
	tag: number;
}

export interface Dispatcher {
	(x: number): number;
	[key: string]: unknown;
}

export interface Marked extends Function {
	mark: number;
}

export interface Empty {}

export interface EmptyChild extends Empty {}

export interface Keyed {
	[hidden]: number;
}

export type AnyObject = object;

export type AnyDefined = defined;

export type RigAlias = Rig;

export type CallableLiteral = { (x: number): number; tag: number };

export interface SymbolCallable {
	(x: number): number;
	[hidden]?: number;
}

export interface OverloadedCallable {
	(value: number): string;
	(value: string): number;
	tag: number;
}

export type CallableIntersection = ((x: number) => number) & { tag: number };

// Its body mentions the interface, and a method takes it as `self`.
export interface Chain extends Part {
	next?: Chain;
	links: Array<Chain>;
	follow(distance: number): Chain;
}

export type OmitFolder = Omit<Folder, "Name">;

export type ReadonlyRig = Readonly<Rig>;

export type PartialFolder = Partial<Folder>;

export type PickRig = Pick<Rig, "Name" | "Extra">;

export type RequiredRig = Required<Rig>;

export type ReadonlyVector = Readonly<Vector3>;

export type Unnamed<T extends Instance> = Omit<T, "Name">;

export interface OmitRig extends Omit<Folder, "Name"> {
	Extra: number;
}

export function rig(value: Rig): number {
	return value.Extra;
}

export function deepRig(value: DeepRig): number {
	return value.Extra;
}

export function numberSlot(value: NumberSlot, slot: Slot<string>): number {
	return value.Value + slot.Value.size();
}

export function combined(value: Combined): string {
	return value.Tag;
}

export function datatypes(spot: Spot, link: Link, hit: Hit, path: Path): string {
	return spot.Label + link.Label + hit.Label + path.Label;
}

export function mapped(a: OmitFolder, b: ReadonlyRig, c: PartialFolder, d: OmitRig, e: Omit<Folder, "Name">): number {
	return b.Extra + d.Extra;
}

export function mappedRigs(a: PickRig, b: RequiredRig, c: Omit<DeepRig, "Name">, d: Unnamed<Folder>, e: ReadonlyVector): number {
	return a.Extra + b.Extra + c.Deep.size() + e.X;
}

// Methods of a mapped type take any `self`.
export function mappedMethods(a: OmitFolder, b: Omit<DeepRig, "Name">): boolean {
	return a.IsA("Folder") && b.IsA("Part");
}

export function chain(value: Chain): number {
	const last = value.follow(1).next ?? value.links[0];
	return last.Position.X;
}

export function callable(fn: Callable): number {
	return fn(1) + fn.tag;
}

export function callables(a: Dispatcher, b: CallableLiteral, c: Marked): number {
	return a(1) + b(1) + b.tag + c.mark;
}

export function moreCallables(a: OverloadedCallable, b: CallableIntersection): number {
	return a("x") + a(1).size() + a.tag + b(1) + b.tag;
}

export function anyObject(value: object): boolean {
	return value !== undefined;
}

export function globalObject(value: Object): boolean {
	return value !== undefined;
}

export function anyDefined(value: defined): boolean {
	return value !== undefined;
}

export function anyEmpty(value: {}): boolean {
	return value !== undefined;
}

export function emptyInterfaces(a: Empty, b: EmptyChild): boolean {
	return a === b;
}

export function keyed(value: Keyed): boolean {
	return value !== undefined;
}

export function aliases(a: AnyObject, b: AnyDefined, c: RigAlias): number {
	return a === b ? 0 : c.Extra;
}

export function optional(a?: Rig, b?: Callable, c?: object, d?: Empty): boolean {
	return a === undefined && b === undefined && c === undefined && d === undefined;
}

export function maybe(a: Rig | undefined, b: Callable | undefined, c: object | undefined, d: Empty | undefined): boolean {
	return a === undefined && b === undefined && c === undefined && d === undefined;
}

export function unions(a: Rig | { x: number }, b: Callable | { x: number }, c: defined | string): boolean {
	return a !== undefined && b !== undefined && c !== undefined;
}

export function arrays(a: Rig[], b: Callable[], c: object[], d: Empty[]): number {
	return a.size() + b.size() + c.size() + d.size();
}

export function fields(holder: { a: Rig; b: Callable; c: object; d: Empty; e?: Rig }): number {
	return holder.a.Extra + holder.b(1);
}

export function constrained<T extends object, U extends Rig>(value: T, other: U): T {
	return other === undefined ? value : value;
}

export function returnsRig(value: DeepRig): Rig {
	return value;
}

export function returnsObject(value: () => number): object {
	return value;
}

export function returnsDefined(): defined {
	return 5;
}

// Controls: these values are tables or plain functions and keep their types.
export interface Plain {
	a: number;
}

export interface PlainChild extends Plain {
	b: string;
}

export interface Group extends CollisionGroupInfo {
	Retries: number;
}

export interface Agent extends AgentParameters {
	Label: string;
}

// A brand that is not from Roblox, and a `Pick` that has no member to show its source.
export type Picked = Pick<Folder, "Name">;

export interface Branded {
	_nominal_Branded: "Branded";
	a: number;
}

export interface Mixed extends Folder, Plain {}

export interface Overloaded {
	(value: number): string;
	(value: string): number;
}

export class Counter {
	constructor(public count: number) {}
}

export function plain(a: Plain, b: PlainChild, c: Group, d: Agent): number {
	return a.a + b.a + c.Retries + d.Label.size();
}

export function plainCallables(a: (x: number) => number, b: Overloaded): number {
	return a(1) + b("x");
}

export function mappedTables(a: Picked, b: Branded, c: Readonly<Branded>): number {
	return b.a + c.a;
}

// A symbol key does not make the value a table.
export function symbolCallables(a: IterableFunction<number>, b: SymbolCallable): number {
	return a() + b(1);
}

export function collections(a: Plain[], b: Map<string, Plain>, c: Counter): number {
	return a.size() + b.size() + c.count;
}

// A member that accepts every object adds nothing to an intersection of tables.
export function intersections(a: object & Plain, b: Empty & Plain, c: Keyed & Plain, d: Plain & { c: number }): number {
	return a.a + b.a + c.a + d.a + d.c;
}

export function opaqueIntersections(a: Rig & { x: number }, b: Callable & { x: number }): number {
	return a.x + b.x;
}

export type Named<T> = { [K in keyof T]: { value: T[K]; owner: object; tag: {} } };

export type OnlyObjects<T> = T extends object ? T : never;

export type Present<T> = { [K in keyof T]: T[K] & {} };

// The members of a mapped type are not known while its parameter is free.
export type StrictOmit<T, K extends keyof T> = Omit<T, K>;

export type StrictPartial<T> = Partial<T>;

export function genericMapped<T extends PlainChild>(
	a: { [K in keyof T]: T[K] },
	b: { readonly [P in keyof T]?: T[P] },
	c: StrictOmit<T, "a">,
	d: StrictPartial<T>,
): unknown {
	return [a.a, b.a, c.b, d];
}

export function pickSome<T, K extends keyof T>(value: { readonly [P in K]?: T[P] }): StrictOmit<T, K> {
	return value as never;
}

// A method of the interface itself takes any `self` after a helper too.
export interface Walker extends Folder {
	go(distance: number): void;
	follow(target: Walker): Walker;
	onStop: (reason: string) => void;
	Next?: Walker;
}

export function mappedOwnMethods(a: Omit<Walker, "Name">, b: Partial<Walker>, c: Readonly<Walker>, d: Walker): void {
	a.go(1);
	a.onStop("end");
	c.go(2);
	c.follow(d).go(3);
}

// Luau cannot read an index signature through an intersection with a class.
export interface Bag extends Folder {
	[key: string]: unknown;
}

export function bag(value: Bag): unknown {
	return value.anything;
}

export interface Values {
	rig: Rig;
	deepRig: DeepRig;
	call: Callable;
	calls: OverloadedCallable;
	folder: Folder;
	omitRig: OmitRig;
}

export function uses(part: Part, handler: () => number, values: Values): void {
	const { rig: aRig, deepRig: aDeepRig, call, folder } = values;
	rig(aRig);
	rig(aDeepRig);
	deepRig(aDeepRig);
	optional(aRig, undefined, handler, 5);
	optional(undefined, call);
	optional();
	mapped(folder, aRig, folder, values.omitRig, folder);
	mappedRigs(aRig, aRig, aDeepRig, folder, new Vector3());
	mappedMethods(folder, aDeepRig);
	callable(call);
	moreCallables(values.calls, call);
	anyObject(handler);
	anyObject(part);
	anyObject({ a: 1 });
	anyObject([1]);
	globalObject(handler);
	anyDefined(5);
	anyDefined("text");
	anyDefined(part);
	anyDefined(handler);
	anyEmpty(true);
	emptyInterfaces(5, handler);
	emptyInterfaces(part, "text");
	keyed(part as never as Keyed);
	aliases(handler, 5, aRig);
	maybe(aRig, undefined, part, "text");
	unions({ x: 1 }, { x: 1 }, 5);
	unions(aRig, call, part);
	arrays([aRig], [], [handler, part], [5, "text"]);
	fields({ a: aRig, b: call, c: handler, d: 5 });
	constrained(handler, aRig);
	plain({ a: 1 }, { a: 1, b: "x" }, { name: "x", mask: 1, Retries: 1 }, { Label: "x" });
	symbolCallables(handler as never, (x) => x);
	intersections({ a: 1 }, { a: 1 }, { a: 1 } as Keyed & Plain, { a: 1, c: 1 });
}

export function named(value: () => number): Named<{ a: number }> {
	return { a: { value: 1, owner: value, tag: 5 } };
}

export function onlyObjects(value: Plain): OnlyObjects<Plain | string> {
	return value;
}

export function present(value: { a?: number }): Present<{ a: number | undefined }> {
	return { a: value.a ?? 1 };
}

// Declared values keep these free of runtime code: spellings next to a member
// that every object satisfies.
export declare const objectAndPlain: object & Plain;
export declare const definedAndPlain: defined & Plain;
export declare const emptyAndPlain: Empty & Plain;
export declare const keyedAndPlain: Keyed & Plain;
export declare const emptyAndArray: Plain[] & Empty;
export declare const emptyAndKeyed: Empty & Keyed;
export declare const stringAndEmpty: string & {};
export declare const stringAndKeyed: string & { [hidden]?: number };
export declare const functionAndEmpty: ((x: number) => number) & Empty;
export declare const instanceAndEmpty: Folder & Empty;
export declare const objectOption: object | undefined;
export declare const functionInterface: CallableFunction;
export declare const pureFunction: Function & ((x: number) => number);
export declare const instanceAndTable: Folder & { Extra: number };
export declare const instanceAndUnknownName: CatalogSearchParams & { Extra: number };
export declare const functionAndTable: ((x: number) => number) & { tag: number };
export declare const indexedInstance: Folder & { [key: string]: unknown };
export declare const indexedCallable: { (x: number): number; [key: string]: unknown };
export declare const methodCallable: { (x: number): number; reset(): void };
export declare const recursiveCallable: { (x: number): number; self: typeof recursiveCallable };
export declare const brandedString: string & { _brand: "name" };
export declare const objectAndText: Array<object | string>;
export declare const objectTuple: [object, string];
export declare const omitFolder: Omit<Folder, "Name">;
export declare const partialUnion: Partial<Folder | Part>;
export declare const omitUnion: Omit<Folder | Part, "Name">;
export declare const omitUnnamed: Omit<CatalogSearchParams, "SearchKeyword">;
export declare const omitPlain: Omit<Plain, "a">;
export declare const pickFolder: Pick<Folder, "Name" | "Parent">;
export declare const nestedHelpers: Partial<Omit<Folder, "Name">>;
export declare const customMapped: { [K in keyof Folder]: 1 };
export type EmptyBrand = string & {};
