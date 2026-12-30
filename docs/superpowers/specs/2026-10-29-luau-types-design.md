# luauTypes: full-fidelity Luau type emission (experimental)

**Date:** 2026-10-29
**Status:** implemented on `feat/luau-types` (experimental, opt-in)

## Summary

`luauTypes` is an opt-in sloptor mode that annotates every compiled file with the richest Luau
type available at each annotation site: parameters, `...`, returns, locals, the `self` of every
method, class instance aliases, enum aliases and `type` / `export type` statements for the file's
interfaces and type aliases. TypeScript mapped, conditional and template literal types become Luau
`type function`s. Luau code that `require`s the output gets real types instead of `any`.

It's separate from `nativeTypes`, the narrow `//!native` annotator, and shares one typed Luau
syntax tree and one TS-to-Luau type builder with it. Because the emitted Luau differs from rbxtsc
by design, the option defaults off. The output targets Luau's new type solver.

## Goals

- Mirror TypeScript as far as Luau allows, at every site Luau can annotate, in every file.
- Fidelity over caution: translate type-level computation into `type function`s where Luau can
  evaluate it. Otherwise fall back to `any` with a recorded loss, commented where it matters.
- Output that passes `luau-lsp analyze` under the new solver in strict mode with zero type or
  syntax errors for every fixture, and a test gate that proves it.
- One builder for both modes. `nativeTypes` must keep producing its byte-exact output.

## Non-goals

- `.d.luau` sidecars or `declare` syntax. Annotations are inline only.
- The Luau-to-TypeScript direction.
- Old-solver support. `keyof<>`, `index<>` and user-defined type functions exist only under the
  new solver (`luau-analyze` default since 0.721, and Roblox Studio has moved to it). sloptor
  doesn't inject a directive to select it.
- Luau's experimental forms: exact tables, `class` statements, `integer`.
- Wrapping long function types or inline unions. Only tables and alias-body unions break.

## The two modes

| | `nativeTypes` | `luauTypes` |
|---|---|---|
| Opt-in | `rbxts.nativeTypes` / `rotor.toml` | `--luauTypes` / `rbxts.luauTypes` / `rotor.toml` |
| Files affected | those with a `//!native` directive | every file |
| Sites | parameters and returns | parameters, `...`, returns, generics, `self`, locals, aliases, classes, enums |
| Policy | widen anything that would hurt native codegen tags | spell everything Luau can say |
| Line layout | single-line, byte-compatible with existing fixtures | tables and alias-body unions wider than 80 columns break one member per line |

Interaction rule, when both are on and a file has a `//!native` directive: the native policy
annotates the signatures (parameters, returns, generics and the colon-form class methods that
come with them), and `luauTypes` annotates the locals and the type aliases.
`TestLuauTypesKeepsNativeSignatures` pins that the signature lines of a native file don't change
when `luauTypes` joins, and that its `TS.async` local still gets the
`(count: number) -> Promise<number>` annotation.

`luauTypes` doesn't depend on a comment directive, and `removeComments` can't turn it off. A
`//!strict` comment passes through as `--!strict` before the header as before, and that's the
only mode directive in the output.

## Architecture

```text
TS checker types ──► typeBuilder (internal/transformer/luautypes*.go) ──► luau.TypeNode tree
                         │ consults typeSpelling                               │
                         │   defaultSpelling  (luauTypes: full fidelity)       │
                         │   nativeSpelling   (nativeTypes, WP3)               ▼
                         ▼                                      luauTypes: render.LayoutTypes
                 alias registry (per file)                                     │
                 type-function translator                                      ▼
                                                           internal/luau/render (types.go)
```

- `internal/luau` holds a node for every production of the Luau type grammar (`TypeReference`,
  singletons, `TypeOptional`, `TypeUnion`, `TypeIntersection`, `TypeTable` with `read`/`write`
  props and indexer, `TypeArray`, `TypeFunction`, `TypeTypeof`, `TypePack`, `TypeVariadic`,
  `TypeGenericPack`), `CastExpression` (`expr :: T`), `TypeAlias` (generics with defaults,
  `Export`) and `TypeFunctionDeclaration`. The renderer decides parenthesization through a
  slot table, and no producer inspects rendered text.
- `typeBuilder` maps `*checker.Type` to `luau.TypeNode` with full fidelity. `typeContext`
  tracks the position (nested, parameter, return, local, alias body), the receiver that
  `self` means for method members, the polymorphic `this`, the declaration the site belongs
  to, and the class-instance flag. `typeSpelling` groups the six decisions a post-pass can't
  reverse (how a type parameter, an enum member and a class value are spelled, which symbols
  get a `type` statement, what it's called, and whether its body is kept). `luauTypes` uses
  `defaultSpelling`. `nativeTypes` plugs in `nativeSpelling` plus `applyNativePolicy`, a post-pass
  over the built tree (`nativetypes_spelling.go`, `nativetypes_policy.go`). `spellingFor` picks the
  native spelling for a `//!native` file when `luauTypes` is off. With both options on, a second
  native-spelled builder serves the three native entry points and its registry is never emitted.
- Every loss is a `fidelityLoss{Kind, TSText, Luau, Reason, Node}` on the builder.
  `State.LuauTypeLosses()` exposes them to tests, and the alias registry turns the
  declaration-level kinds into comments.
- `luautypes_alias.go` is the registry: placement, exports, mirrors, and naming.
  `luautypes_emit.go` decides what each signature and local is annotated with.
  `luautypes_class.go` emits the typed class and enum output. `luautypes_typefunction.go` and
  `luautypes_typefunction_prelude.go` translate type-level alias bodies into `type function`s.

## Mapping (TypeScript to Luau), as implemented

Pinned by `luautypes_builder_test.go` over `testdata/luautypes/src/*.ts`.

| TypeScript | Luau | Loss recorded |
|---|---|---|
| `number`, `string`, `boolean` | the same | |
| `any`, `unknown`, `never` | the same; an `any` member makes a union `any` | |
| `undefined`, `null`, `void` | `nil` nested; `()` as a declared return; `T?` as a union member; `null \| undefined` is `nil` | |
| `"x"`, `true`, `false` | singletons, escaped (`"a\"b\\c\n"`); `true \| false` is `boolean`, `boolean \| undefined` is `boolean?` | |
| number literals, `bigint` | `number`; `1 \| 2` is `number`, `"a" \| 1` is `"a" \| number` | NumberLiteral, BigInt |
| template literal | `string` | TemplateLiteral |
| `symbol`, symbol-keyed members | `any`; the member is skipped | SymbolKey |
| `object`, `{}`, `defined`, an interface without members or with only symbol keys | `unknown`: functions, userdata and, for all but `object`, primitives satisfy them; a union with one of them written in place is `unknown` | |
| an interface that extends a Roblox class or datatype or `Function` | its bases and a table of its own members, `Folder & { Extra: number }`; `any` when Luau cannot name a base, or with an index signature over a Roblox type (`Folder & { [string]: unknown }` has no readable key) | Unspellable for `any` |
| a callable with named members or an index signature | its call signatures and a table, `((x: number) -> number) & { tag: number }` | |
| `Partial`, `Required`, `Readonly`, `Pick`, `Omit` over a Roblox type or an interface that extends one | a call of the prelude, `__Omit<Folder, "Name">`, or `__luauTypes.Omit<Folder, "Name">` in a package | |
| any other mapped type over a Roblox class | `any` | Unspellable |
| a mapped type whose keys depend on a free type parameter, `{ [P in K]: T[P] }` | `any` | |
| `A \| B` | `TypeUnion`, members deduped structurally (`Array<number> \| number[]` is `{ number }`), optional over a union parenthesized `(string \| number)?`, a function member parenthesized `string \| ((n: number) -> string)` | |
| `A & B` | an intersection of tables, function types and Roblox types (members that every object satisfies dropped), `Folder & { Extra: number }`, overloads `((n: number) -> string) & ((s: string) -> number)`, also inside an alias; anything else, a branded primitive for one, is `any` | Unspellable |
| interface, object type | `TypeTable`; `readonly` is `read`; optional members `T?`; non-identifier and keyword keys quoted (`["kebab-case"]`, `["1"]`, `["end"]`); a method takes `self: <the alias>` and a function-typed property takes no `self`; an optional method is `((self: Shape) -> ())?`; a written `this` parameter is its type; the polymorphic `this` is the alias | |
| a method of an anonymous object with no name to refer to | `self: any` | ObjectLiteralSelf |
| index signatures | one indexer: `[string]: V`, `[number]: V`, both with one value `[any]: V`, both differing `[any]: any`; `readonly` is `read [string]` | IndexerCollapsed |
| `Record<K, V>` (resolved) | props for literal keys, an indexer for `string`/`number` keys; `Partial<Point>` is `{ x: number?, y: number? }`, `Readonly<Point>` is `{ read x: number, read y: number }` | |
| `T[]`, `ReadonlyArray<T>`, `readonly T[]` | `{ T }`, `{ read T }` | |
| `[A, B]` as a value type | `{ A \| B }` (`{ read A \| B }` when readonly, `{ number }` for `[number, number]`) | Tuple |
| `Map`/`ReadonlyMap`/`WeakMap`, `Set`/`ReadonlySet`/`WeakSet` | `{ [K]: V }`, `{ read [K]: V }`; `{ [T]: true }`, `{ read [T]: true }` | |
| `LuaTuple<[...]>` as a return | a pack: `(number, string)`, `(number, string?)`, `(number, ...string)`, `()`; `LuaTuple<[...]> \| undefined` and `LuaTuple<string[]>` are `...any` (`?` after a pack would mean an optional function); inside a callback type `cb: () -> (number, string)` | OptionalPack, Unspellable |
| `LuaTuple` anywhere else | `any` | LuaTupleOutsideReturn |
| function type | `TypeFunction`: own generics declared, constraints dropped; named parameters when the name is a Luau identifier (`until` makes the parameter unnamed: `(number) -> ()`); parameters past the required count `T?`; rest `...E`; `this` first; returns through the pack rules, a union return parenthesized `() -> ({ string } \| { number })`, a function return right-associative `() -> (n: number) -> (s: string) -> boolean` | ConstraintDropped (once per parameter) |
| rest typed by a tuple or a bare type parameter | `...any` | Unspellable |
| type parameter in scope | `T` by name, no constraint substitution; out of scope (a class's parameter at a static, an enclosing alias's) `any` | Unspellable |
| `keyof T`, `T[K]` with `T` unresolved | `keyof<T>`, `index<T, K>` (new solver) | |
| deferred conditional type | its constraint or apparent type, else `any` | Unspellable |
| `typeof x` | `typeof(x)` when `x` is a top-level `const`, function or class of this file declared before the use, not imported and not renamed; otherwise the resolved type | |
| Roblox datatypes, `Instance` subclasses, `Enum`, `EnumItem`, `Enums` | by name (`Vector3`, `vector`, `CFrame`, `Part`, `RBXScriptSignal`); `Enum.Material`, and `Enum.Material.Plastic` is `Enum.Material` (Luau names the enum, never an item); a Roblox type Luau cannot name is `any` | Unspellable |
| class instance | a reference to the class's instance alias (`Foo`, `Box<number>`) | |
| `typeof Foo`, construct signatures | the structural `{ new: (x: number) -> Foo, make: () -> Foo }` table: `new` plus the statics, no `self` on static functions, `prototype` left out; a cycle through it goes through a synthesized `Anonymous_N` alias | |
| enum type, enum member | `Direction`, `"up"`; a numeric enum is `number` | NumberLiteral |
| library interfaces (`Promise<T>`, `Generator<...>`) | one mirrored hoisted alias; a self reference with other arguments is `any` | RecursiveAliasArgs |
| recursive anonymous object type | a hoisted `Anonymous_N` alias | |
| nesting past 64 levels | `any` | DepthExceeded |

## Aliases, exports, imports, naming

Pinned by `luautypes_alias_test.go` over `aliases.ts`, `imports.ts` and `lib/shapes.ts`.

- Every top-level interface, type alias, enum and class of the file gets a `type` (or
  `export type`) statement at its declaration, after the declaration's leading comments. A
  merged interface emits one statement, at its first declaration, with every member. An alias
  body may be any built type: `export type Mode = "r" | "w"`, `export type Literal = "x"`,
  `export type Handler = (value: number) -> ()`.
- Generic aliases keep their generics and defaults: `Boxed<T = number>`, `Pair<A, B = A>`. A
  default is dropped when it refers to a parameter declared at or after its own, and then every
  default before the last defaulted parameter too, since Luau defaults must be trailing. A
  parameter Luau can't name (`until`) is left out of the generic list and every reference to
  it widens to `any`: `Labeled<until = string, T = until>` becomes
  `export type Labeled<T = any> = { label: any, value: T }`, and uses drop that argument.
- A recursive alias must reference itself with its own parameters (`Tree`, `Chain<T>` do).
  `Weird<T> = { nested?: Weird<T[]> }` spells the member `any` and prints
  `-- luauTypes: Weird<T[]> spelled as any: a recursive alias must be referenced with its own
  type arguments` before the statement.
- An alias of a `LuaTuple` is never emitted (a pack isn't a type). Its uses inline the pack at
  returns and widen elsewhere.
- Exported means: an `export` modifier (`export default interface` included), an
  `export { X }` / `export type { X }` specifier, a member of an exported namespace chain, or an
  ambient export context. `export =` modules still emit `export type`, because Luau's
  `export type` is independent of the returned value. A mirrored type is never exported again.
- Everything that isn't a top-level declaration of the file is hoisted after the header (the
  `local TS` import, then the `require` of the helper module in a package file that reads it),
  before the file's first statement, in registration order: nested
  declarations under flattened names (`Geometry.Size` is `export type Geometry_Size`), ambient
  declarations, class expressions, synthesized `Anonymous_N` aliases, and every type from
  another file, `node_modules` or the lib. Imported types are mirrored under their local import
  name (`import { Box as Container }` gives `type Container<T> = { item: T }`, and a namespace
  import gives `NS_Name`) because `TS.import` is opaque to Luau's checker and consumers may lack
  definition files. The lib's `Promise<T>` mirrors with its namespace member flattened to
  `Promise_Status`.
- Names are unique per file, in first-registration order: the base name, then `_2`, `_3` and so
  on, on a collision with another alias, a Luau builtin, a type-function name (`keyof`, `index`,
  `setmetatable` and others), a Roblox extern type (an own `interface Part` is `Part_2`), or any
  type-parameter name used anywhere in the file (a bare `T` inside an alias body must always be
  the generic). Value names are a separate namespace.

## Emission sites

Pinned by `luautypes_emit_test.go` over `emission.ts` and `locals.ts`.

- Parameters: `a: number`. `?` or an initializer makes it `string?`. A rest parameter annotates
  `...: string` (and `restArray(...: string): { string }` keeps `local rest = { ... }`). A
  destructured parameter annotates its temp, `_param: { x: number, y: number }`,
  `_param_1: { string }`. A written `this` parameter is `self: { x: number }`.
- Defaulted parameters: rbxtsc's `if c == nil then c = 2 end` refines nothing in either solver,
  so the default is followed by a same-named shadow, `local c = c :: number`. The shadow is
  skipped when the parameter's type admits `nil` anyway.
- Returns: `: boolean`, `: (number, string)`, `: ()` for a void function, and `: ...nil` for a
  void function whose body has an explicit `return` (rbxtsc emits `return nil` for a bare
  `return`, which a `()` pack rejects, while a `nil` return rejects a body that falls off its
  end, and `...nil` satisfies both).
- Async functions: the emitted callback returns the settled type, `TS.async(function(n: number):
  number`, and the local that holds it gets the full type,
  `local fetched: (n: number) -> Promise<number> = ...`. `local value = TS.await(...)` and a
  destructured `local _binding = TS.await(...)` follow the locals rule and stay unannotated.
- Generators keep the mirrored alias: `counter(limit: number): Generator<number, nil, unknown>`.
- Generics: `local identity = function<T>(value: T): T`; a function's own type parameters are
  declared on the function, an enclosing function's stay in scope by name.
- Methods are never emitted in colon form: colon-form `self` is a fresh inferred table unrelated
  to any alias, `self.nope` passes without an error and every `self:method()` returns `unknown`
  (probe `method-colon-self.luau`). Class methods become `function Foo.get(self: Foo)`;
  object-literal methods become `inc = function(self: Counter): ()` with the literal's contextual
  alias or a written `this`, and `self: any` (ObjectLiteralSelf) when the literal has no name.
- Locals read like hand-written Luau: an initialized local takes its type from the value, so
  `local count = 0`, `local value = if flag then "a" else 1`, `local aNumber =
  _primitives.aNumber` and `local typed = { ... }` stay unannotated even when the TypeScript
  declaration has a written type or the value comes out of `TS.import` or `TS.await`. A local
  gets `: T` only when it has no initializer (`local label: string?`, the hoisted
  `local later: () -> number`), when its written type is not the initializer's own widened type
  (an upcast such as `local box: Box<number> = pair`, or a narrowing such as
  `local mode: "r" | "w" = "r"`, where inference would keep the wrong type), or when it holds a
  `TS.async` function, whose only signature is the annotation. "Its own type" means mutual
  assignability between the written type and the initializer's type with literals widened to
  their base. Classes, enums and namespaces are declared by their own transforms.
- Logical chains: the `_condition` temp of `a ?? b`, `a || b`, `a && b` is re-bound to the
  expression's TypeScript type once the chain has assigned it (`local _condition = _condition ::
  string`), because Luau types the temp as the union of everything assigned to it. A literal
  spilled to a temp by such a chain keeps its emitted form (`_object.host = _condition`, never a
  pinned key).

## Classes

Pinned by `luautypes_class_test.go` over `classes.ts`; the probes under
`testdata/luautypes/probes` (re-run by `TestLuauTypesClassIdiomProbes`) settled the class layout
on luau-analyze 0.730 and luau-lsp 1.70.1 under both solvers.

```luau
export type Foo = { x: number, get: (self: Foo) -> number }
local Foo = setmetatable({}, {
	__tostring = function()
		return "Foo"
	end,
})
do
	Foo.__index = Foo
	function Foo.new(x: number): Foo
		local self = (setmetatable({}, Foo) :: any) :: Foo
		return Foo.constructor(self, x) or self
	end
	function Foo.constructor(self: Foo, x: number)
		self.x = x
	end
	function Foo.get(self: Foo): number
		return self.x
	end
end
```

- The instance alias is structural, at the declaration, with every property and method, inherited
  ones included, flat. TypeScript classes are structural, which lets width subtyping give
  `Derived <: Base` exactly as TS. `typeof(setmetatable({} :: Fields, Foo))` was rejected: the
  metatable part is compared invariantly, which means `Derived <: Base` never holds, and the
  alias would have to follow `local Foo`.
- The class table is initialized on its declaration line. rbxtsc's `local Foo` followed by
  `do Foo = setmetatable(...) end` types `Foo` as `T?` inside every function of the block, and
  every `Foo.*` use there reports "could be nil" as an error. Only `Foo.__index = Foo` and the
  function definitions stay in the `do` block. For `extends`, `local super = <heritage>` is
  declared right before the table (`__index = super`), so that the heritage expression still
  runs exactly once.
- `constructor` stays out of the alias and is called through the class table:
  `return Foo.constructor(self, x) or self`. With it in the alias, differing constructor arities
  break `Derived <: Base` (properties are invariant). The plain `or self` is accepted against a
  `-> ()` constructor. `new` takes the constructor's parameters (an implicit derived constructor
  forwards the inherited construct signature instead of a bare `...`), returns `Foo<T...>`, and
  builds `self` through the double cast `(setmetatable({}, Foo) :: any) :: Foo`. Abstract
  classes have no `new`. An abstract class without `extends` stays a plain `{}` table.
- An inherited or overridden method keeps `self` typed as the class that first declared it,
  while its own definition takes the derived class: `Dog`'s alias lists
  `speak: (self: Animal) -> string` and `function Dog.speak(self: Dog): string`. Redeclaring
  `self` as the derived class breaks subtyping (`self` is contravariant), and the
  `Base & { own }` form prints expanded intersections in diagnostics.
- Luau has no class-level generic scope, and every instance function re-declares the class
  generics before its own: `function Box.map<T, U>(self: Box<T>, transform: (value: T) -> U):
  U`. A generic subclass passes its parameter down (`get: (self: Box<T>) -> T` inside
  `Pair<T>`), an instantiated one passes the argument (`self: Box<number>`).
- Statics take the class table: `function Animal.create(self: typeof(Animal), name: string):
  Animal`. Static properties are assigned after the functions and inferred. `__tostring` is
  `function Foo.__tostring(self: Foo): string`.
- Private and protected members are exposed and `readonly` is dropped on class instances
  (constructors write through `self`), one PrivateExposed / ClassReadonlyDropped loss per class.
- A class referenced before its declaration keeps rbxtsc's hoisted `local Late: any`
  (Unspellable): the class table has no type Luau can name before it exists.
- Class expressions hoist their alias under the class name (`Inner`), the assigned variable's
  name (`Anonymous`), or `AnonymousClass_N`; a named class expression keeps its inner name as a
  local of the block.
- An imported class is mirrored like any other imported type, with the interface it implements
  typing the `self` of the methods that interface declared, and the import local is annotated
  with the class value: `local Circle: { new: (radius: number) -> Circle } = TS.import(...)`.
- `typeof Foo` as a TypeScript type stays the structural `{ new: ..., statics }` table.

With `luauTypes` off, classes keep the rbxtsc output byte for byte
(`TestLuauTypesClassesOffKeepRbxtscShape`).

## Enums

Pinned by `TestLuauTypesEnums` and probe `enum-string.luau`.

- A string enum is a union alias and a read-only map:
  `export type Direction = "up" | "down"` then
  `local Direction: { read Up: "up", read Down: "down" } = { Up = "up", Down = "down" }`.
- Numeric enums get `export type Codes = number` (NumberLiteral) and a writable table with the
  inverse indexer, `local Codes: { A: number, B: number, C: number, [number]: string }`. The
  `setmetatable({}, { __index = _inverse })` it starts from is cast `:: any`, because the empty
  table isn't a subtype of the annotated type until the members are assigned. A mixed enum is
  `number | "two"` with the matching member types.
- A `const enum` emits the alias alone; a `declare enum` is mirrored as a hoisted alias when
  referenced. An enum referenced before its declaration keeps the hoisted local, annotated with
  its object type, and is assigned at the declaration after its alias.

## Type functions

Pinned by `luautypes_typefunction_test.go` over `typefunctions.ts`, which asserts the complete
body text of every emitted type function and probes each one through the analyzer with one right
and one wrong table.

- Trigger: a generic type alias whose body contains a mapped, conditional or template literal
  node. A body that's only `keyof T` / `T[K]` stays an alias over Luau's built-ins:
  `export type Values<T> = index<T, keyof<T>>`.
- The translator works from the TypeScript syntax tree of the body and emits Lua over the `types`
  library: a type parameter, `infer` variable or mapped key is the local holding its `type`;
  `keyof T` loops `T:properties()` into a union; `T[K]` is `T:readproperty(K)` (distributed over
  a union key) or, inside the mapped type that iterates `T`, the property record itself; a
  homomorphic mapped type (`[K in keyof T]`, or `[K in P]` with `P` bound by `keyof T`) is
  `types.copy(T)` plus a per-property rewrite honouring `?`, `-?`, `readonly`, `-readonly` and
  an `as` clause; any other mapped type builds `types.newtable()` from the key union (a
  template key becomes a property, `string`/`number` an indexer); a conditional is
  `if item:issubtypeof(U) then X else Y`, distributed over the components of a naked type
  parameter (`types.never` when empty); `infer` is supported in `T extends (infer U)[]` (the
  number indexer's read result) and `T extends (...args: any) => infer R` (the first return);
  a template literal concatenates singleton values and is `types.string` once a hole isn't a
  singleton; unions, intersections, optionals, literals, primitives and static object, array
  and function types go through `types.unionof`, `types.intersectionof`, `types.optional`,
  `types.singleton`, `types.newtable`, `types.newfunction`.
- Bodies are self-contained: the helpers a body needs (`distribute`, `join`, `withoutnil`,
  `keys`, `indexof`, `template`, `returnof`) are `local function`s at the top of that body,
  because a type-function body has no access to outer names.
- Parameters are annotated `T: type` (`type function Partial2(T: type)`): without it an early
  `return T` over-constrains the inferred return type and the body fails to type-check even
  though it evaluates (probe `type-function-param-annotated.luau`).
- The prelude maps TypeScript's built-in helpers used generically to hand-written twins. In a
  game or a model, and in a file of no project, each file declares the ones it uses, hoisted
  after the header and never exported: `__Partial`, `__Required`, `__Readonly`, `__Pick`,
  `__Omit`, `__Record`, `__Exclude`, `__Extract`, `__NonNullable`, `__ReturnType`,
  `__Parameters` (`fill<T>(partial: __Partial<T>, defaults: T): T`). `__Partial` ends with
  the worked `Partial2` body. A package reads them from its helper module instead; see the next
  section. The points below name the per-file form, and hold for both.
- `__Partial`, `__Required`, `__Readonly`, `__Pick` and `__Omit` also map a class and each part of
  an intersection. The `members` helper reads a class and its parents into a table. A method there
  takes its class as `self`, so a call on the table would fail; the `method` helper makes `self`
  `any`. It tells a method from a callback by that first parameter. Luau's type functions cannot
  read the parameters that follow `self` in a class declaration (`parameters()` raises
  "unsupported type pack type"), and only a method has them in that form. The helper then finds
  their number with `issubtypeof` and makes each one `any`; the returns stay exact. So Luau does
  not check these arguments, and an overload that takes more arguments also matches a call that
  leaves them out. A method of an interface over a class takes the whole intersection as `self`:
  only that parameter becomes `any`. `__Required` keeps the members of a class as they are: none is
  optional, and `Parent` can be `nil`.
- A nil check on a member whose type is the interface itself (`Next?: Rig` on `Rig extends Folder`)
  gives a false error in the new solver; a local copy of the member avoids it.
- Call sites: a complete translation keeps the call-site spelling at every use, closed
  arguments included (`partial: Partial2<Config>`, `handlers(): Handlers<"click" | "hover">`),
  except where a return annotation comes from the signature's resolved type (`first(values: {
  number }): number`). A fallback, a prelude helper over plain tables or an alias of another file with closed
  arguments expands eagerly from the checker's resolved type, which is exact
  (`partialConfig(value: { host: string?, port: number? }): { host: string }`); a generic use
  always names it (`unwrap<T>(value: Unwrap<T>): Unwrap<T>`).
- Fallbacks: an `infer` outside the two supported forms, an `as` clause or a value naming
  another alias or type (`Uppercase`, `Box`, `Promise`), or a self reference make the whole alias
  `export type Name<T> = any` under a comment such as `-- luauTypes: Boxed<T> spelled as any:
  ``Box`` names a type outside the type function; type-function bodies see no outer names`, with
  the loss kind of the construct that blocked translation (InferType, KeyRemap, MappedType,
  ConditionalType).

## The helper module of a package

Pinned by `luau_types/tests/helper_module.rs` over `testdata/transformer-unit/luautypes-package`,
and by `rotor_compile`'s `tests/luau_types_helper.rs` for the build.

- A project of type `package` with `luauTypes` on gets one module, `__luauTypes.luau`, in the
  root of `outDir` (`__luauTypes.lua` with the `.lua` output extension). It holds all eleven
  prelude functions as `export type function Partial(T: type)` and so on, without the `__`
  prefix, and ends with `return {}` so that a `require` of it succeeds at run time. A body is
  the per-file body: only the declared name changes, the name the body uses to call itself, and
  `export`. Each body keeps its own `method` and `members` helpers.
- The text is constant for one sloptor version: the header comment, then the eleven functions.
  It doesn't depend on the project or on which helpers the project uses.
- No file of the package declares a prelude function. The registry entry of a helper has no
  statement. A use is a qualified reference through the local that binds the module:
  `local __luauTypes = require("./__luauTypes")`, then `__luauTypes.Partial<T>`. The `require`
  follows the header and comes before every hoisted alias, so a mirrored imported type that
  uses a helper can read it. A file that builds no such reference gets no `require`. A mirrored
  type from another package also refers to the module of the project being built; no `require`
  crosses a package boundary.
- The local is `__luauTypes`, a fixed name, because a type reference names its module by text.
  In a package with `luauTypes` on, `__luauTypes` is a reserved identifier
  (`noReservedIdentifier`), the way `TS` is everywhere, so no value of a file can take it.
- The path is a relative string `require`, which `luau-analyze`, `luau-lsp analyze`, the Luau
  CLI and Roblox Studio resolve without a sourcemap. With `k` the number of folders between the
  root of `outDir` and the folder of the output file:
  - a file that isn't an `init` file: `./__luauTypes` for `k = 0`, else `../` `k` times, then
    `__luauTypes`;
  - an `init` file (`init.luau`, `init.server.luau`, `init.client.luau`): `@self/__luauTypes`
    for `k = 0`, `./__luauTypes` for `k = 1`, else `../` `k - 1` times, then `__luauTypes`. In
    an `init` file, `./` is the folder that holds the folder of the file.
- An unresolved `require` makes each use a strict-mode error (`Unknown type
  '__luauTypes.Partial'`), not `any`, so a wrong path fails the analyzer tests.
- A type function body can't call a type function of another module (`Type function cannot
  reference outer local`). No translated body calls a prelude function, and that must stay so.
- The build writes the module on every build of such a project, also when no file uses a
  helper, through the output writer that skips unchanged text. Full, incremental and watch
  builds then give the same `outDir` without a project-wide use count. The module is not counted
  as a compiled file.
- The module has no source, so the build names it as an output of the tsconfig in the output
  record (`rbxts.outputs.tsbuildinfo`). The removal of orphaned outputs keeps it while this
  tsconfig makes it or the record lists it for another tsconfig with the same `outDir`. A build
  with `luauTypes` off removes it, unless such a tsconfig still makes it.
- An input, compiled or copied, whose output takes the name of the module in the root of
  `outDir` fails the build with the project-level diagnostic `luauTypesHelperModuleCollision`,
  which names its path. That is a file there named `__luauTypes.<anything>`
  (`src/__luauTypes.ts`, `.tsx`, `.server.ts`, a hand-written `.luau`, `.json`), and the folder
  `__luauTypes` with any content: beside the module, the folder makes the string `require`
  ambiguous. The check runs before the build writes the module, so no hand-written file is
  replaced. In a build in place, the module is among the inputs; it is accepted when the output
  record lists it.
- Game and model projects keep the prelude in each file. A game maps the folders of `outDir` to
  different services, so one module in the root of `outDir` isn't reachable by the same relative
  path in the DataModel. `nativeTypes` alone never reads the module.

## Fidelity-loss policy

The kinds are NumberLiteral, Tuple, TemplateLiteral, SymbolKey, BigInt, ConstraintDropped,
IndexerCollapsed, RecursiveAliasArgs, LuaTupleOutsideReturn, OptionalPack,
ClassReadonlyDropped, PrivateExposed, ObjectLiteralSelf, MappedType, ConditionalType,
InferType, KeyRemap, ThisType, DepthExceeded, and Unspellable.

The builder records each loss with the checker's spelling of the TS type, the Luau text that
replaced it, a reason, and the declaration it belongs to. Only declaration-level losses
attributed to an alias body become comments, one
`-- luauTypes: <TS types> spelled as <Luau>: <reason>` line per (replacement, reason) pair before
the statement. The commented kinds are MappedType, ConditionalType, InferType, KeyRemap, and
RecursiveAliasArgs. Per-use losses (tuples, number literals, dropped constraints, collapsed
indexers) stay out of the output. Tests assert them through `LuauTypeLosses()`.

## Verification

- `TestLuauTypesFixturesAnalyzeClean` renders every fixture under `testdata/luautypes/src` with
  the option on and hands it to a real analyzer: `luau-lsp analyze
  --definitions=testdata/luautypes/sloptor.d.luau --flag:LuauSolverV2=true`, with a `.luaurc`
  of `{"languageMode": "strict"}` next to the module (luau-lsp has no mode flag and defaults to
  the old solver). It falls back to `luau-analyze --mode=strict` without the stub, and skips
  when neither is installed (both are mise tools). Only `TypeError` and `SyntaxError` lines
  count, never lints. The stub declares `TS`, `script`, `game`, `Enum` and a few extern types,
  and fixtures use only those names.
- `TestLuauTypesClassIdiomProbes` re-runs the hand-written probes that settled the class, enum
  and type-function layouts and asserts the exact set of lines the analyzer rejects. A probe
  that starts failing elsewhere means the analyzer moved, not sloptor.
- The builder, alias, emission, class and type-function tests pin exact rendered lines (in
  order, as whole lines) and the loss kinds, and the type-function tests pin complete bodies
  verbatim. `TestLuauTypesGolden` compares every fixture byte for byte against
  `testdata/luautypes/golden/` (`go test ./internal/transformer -run TestLuauTypesGolden -update`
  rewrites them) and pins a few policy lines so a blind update can.t regress them.
- The helper module tests render the fixtures of `testdata/luautypes-package` as a package, write
  them at their places in an `out` folder beside the module, and load the folder: the analyzer
  must accept every file (one user beside the module, in a folder, in the root `init` file and
  in the `init` file of a folder), accept `{}` and `{ x = 1 }` for `Partial<{ x: number }>`
  through the module and reject `{ x = "no" }`, and the Luau CLI must load each file. They skip
  like the others when the tool isn't installed.
- `TestLuauTypesKeepsNativeSignatures` pins the interaction rule, and the native fixture tests
  pin that `nativeTypes` output is unchanged.

## Known limitations and follow-ups

- New solver only. Under the old solver `keyof<T>`, `index<T, K>` and every `type function`
  are unknown type names, and the class idiom relies on new-solver subtyping.
- `[A, B]` as a value type is `{ A | B }`, and the positions are lost, because Luau has packs
  only in parameter and return positions.
- Number literal types are `number` (Luau has no number singletons), and a numeric discriminant
  no longer narrows a union. Template literal types are `string`.
- `LuaTuple<[A, B?]>` is `(A, B?)`, and a Luau pack requires every element: a short return
  must pass `undefined` explicitly.
- A generic method inherited through a subtype receiver (`pair.map(...)` where `map` is
  declared on `Box<T>` with `self: Box<T>`) can't instantiate its generic in the new solver.
  Call it through the base type.
- Names are handed out in first-registration order. A mirrored library or imported type that's
  referenced before the file's own same-named declaration is reached takes the base name, and
  the own declaration gets `_2`.
- `export { X as Y }` marks `X` exported but keeps `X` as the alias name. The Luau export isn't
  renamed.
- A void function with an explicit `return` is `...nil`, the one pack both `return nil` and
  falling off the end satisfy. A reader expecting `()` gets the odd spelling instead.
- Static functions inside a `typeof Foo` table have no `self` parameter, which means a
  TypeScript `typeof Foo` value can be called only in dot form.
- A rest parameter typed by a bare type parameter or a tuple is `...any`.
- `declare` output isn't emitted. Ambient declarations of the project are mirrored into each
  consumer file instead.
