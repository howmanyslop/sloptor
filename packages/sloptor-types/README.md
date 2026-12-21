# @rbxts/sloptor-types

A replacement for `@rbxts/compiler-types` for projects that compile with
[Sloptor](https://docs.howmanysmall.com/sloptor/). Install it under the
`@rbxts/compiler-types` name, so `@rbxts/types` and `typeRoots` find it:

```json
"@rbxts/compiler-types": "npm:@rbxts/sloptor-types@^3.0.3"
```

It adds to the upstream declarations:

- The declarations that `using` and `await using` need: `Symbol.dispose`,
  `Symbol.asyncDispose`, `Disposable`, `AsyncDisposable` and the `SuppressedError` type.
  `Instance` and `RBXScriptConnection` are disposable, so
  `using part = new Instance("Part")` destroys the part at the end of the block.
- The TypeScript 6 iteration arity: `Iterable`, `AsyncIterable`,
  `IterableIterator` and `AsyncIterableIterator` take `Returns` and `Next` type
  parameters, so editors and type-aware linters accept spreads of strings, maps
  and sets.

The package version is the Sloptor version it ships with.

## Source

A copy of
[`@rbxts/compiler-types`](https://github.com/roblox-ts/compiler-types) 3.0.0-types.0
(MIT, see [`LICENSE`](LICENSE)), from
<https://registry.npmjs.org/@rbxts/compiler-types/-/compiler-types-3.0.0-types.0.tgz>
@ a13fdb1171895c7ed1a7f091d18031534e988886. The changes are in
`types/Iterable.d.ts` (the arity), `types/Symbol.d.ts` and `types/Disposable.d.ts`
(the `using` declarations, referenced from `types/core.d.ts`).
