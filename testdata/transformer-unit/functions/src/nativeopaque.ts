//!native
// Types whose value need not be a table, for the native annotations. A wrong tag
// sends every call back to the interpreter, so these parameters stay unannotated.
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

export type OmitFolder = Omit<Folder, "Name">;

export type ReadonlyRig = Readonly<Rig>;

export type PartialFolder = Partial<Folder>;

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

export function callable(fn: Callable): number {
	return fn(1) + fn.tag;
}

export function callables(a: Dispatcher, b: CallableLiteral, c: Marked): number {
	return a(1) + b(1) + b.tag + c.mark;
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
	return other.Extra > 0 ? value : value;
}

export function returnsRig(value: Part): Rig {
	return value as Rig;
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

export interface Request extends RequestAsyncRequest {
	Retries: number;
}

export interface Agent extends AgentParameters {
	Label: string;
}

// A `Pick` without the marker member, and a brand that is not from Roblox.
export type Picked = Pick<Folder, "Name">;

export interface Branded {
	_nominal_Branded: "Branded";
	a: number;
}

export interface Overloaded {
	(value: number): string;
	(value: string): number;
}

export class Counter {
	constructor(public count: number) {}
}

export function plain(a: Plain, b: PlainChild, c: Request, d: Agent): number {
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

export function literalBrand(a: string & {}, b: string & { [hidden]?: number }): number {
	return a.size() + b.size();
}
