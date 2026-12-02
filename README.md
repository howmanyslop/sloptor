<h1 align="center">sloptor</h1>

<p align="center"><em>TypeScript to Luau, at native speed.</em></p>

<p align="center">
  <a href="https://github.com/howmanyslop/sloptor/releases"><img src="https://img.shields.io/github/v/release/howmanyslop/sloptor?include_prereleases" alt="latest release"></a>
  <a href="https://github.com/howmanyslop/sloptor/actions/workflows/ci.yaml"><img src="https://github.com/howmanyslop/sloptor/actions/workflows/ci.yaml/badge.svg" alt="ci"></a>
  <img src="https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Luau-00A2FF" alt="Luau">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT license"></a>
</p>

sloptor is a native TypeScript-to-Luau compiler for Roblox, written in Rust. It's a faster replacement for `rbxtsc`, the [roblox-ts](https://roblox-ts.com) compiler, with native [Flamework](https://flamework.fireboltofdeath.dev) and JECS transforms. The TypeScript engine is [tsrs](https://github.com/oxc-project/tsrs), a Rust port of [typescript-go](https://github.com/microsoft/typescript-go), and the emitted Luau is checked byte for byte against `rbxtsc` 3.0.0, with deliberate differences documented.

The project was called rotor until it was renamed, which is why the config file is still `rotor.toml`.

**[Documentation](https://docs.howmanysmall.com/sloptor/)** · [Commands](https://docs.howmanysmall.com/sloptor/commands/) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)

## Install

```sh
mise use -g github:howmanyslop/sloptor@3.0.0-beta.7   # or rokit, aftman, foreman
```

Binaries ship for macOS (arm64), Linux (x64 and arm64), and Windows (x64). Release archives, source builds, and every other option: [Install](https://docs.howmanysmall.com/sloptor/guide/install/).

## What it does

```sh
sloptor check ./my-game -w     # native TypeScript checking in watch mode
sloptor build ./my-game -w     # compile to Luau with incremental rebuilds
```

- Compiles TypeScript and TSX to Luau using your existing `tsconfig.json`, `@rbxts/*` packages, and supported transformer plugins. [Migrate from rbxtsc](https://docs.howmanysmall.com/sloptor/guide/migrate/).
- Watches source files, rebuilds affected outputs, and builds project references in dependency order.
- Emits Luau, TypeScript declarations, and source maps, with a typed JavaScript `createBuildSession()` API for driving builds.
- Native transforms for Flamework (opt-in via `rotor.toml`) and JECS, plus compile-time macros: `$env`, `$file`, `$keys`, `$nameof`, and `$getModuleTree`.

The public commands are `build`, `check`, `diagnostics`, `lsp`, `clean`, `schema`, `completion`, and `version`. Every command and flag: [Commands](https://docs.howmanysmall.com/sloptor/commands/).

## Benchmarks

A cold build of the 401-file benchmark project takes **72.6 ms** with sloptor and **1,570 ms** with `rbxtsc`.

How much faster sloptor is than each alternative, as the geometric mean of median wall time over seven projects (1 to 401 files, 40 runs each after 5 warmups):

| Scenario | vs `rbxtsc` | vs [rbxtsgo](https://github.com/plasma-node/rbxtsgo) | vs [rbxtsc-rs](https://github.com/michaelmitchell-bit/rbxtsc-rs) | vs rbxts-rs |
|----------|------------:|------------:|------------:|------------:|
| Cold build | **27.1×** | **1.84×** | **1.27×** | **1.44×** |
| One-file edit | **24.6×** | **1.83×** | **1.86×** | **1.29×** |
| No-op rebuild | **119.2×** | **7.01×** | **9.94×** | **7.40×** |

sloptor was the fastest tool on every project in every scenario, and no successful rival run used less peak memory. rbxtsc-rs failed every run of the `async` project, so its means cover six projects; rbxts-rs failed five of the seven, so its means cover two. Measured with sloptor 3.0.0-beta.7, rbxtsgo 0.1.1, rbxtsc-rs `3f53d66`, rbxts-rs 0.1.6, and rbxtsc 3.0.0 on an Apple M4 Pro with `--checkers 4`.

The `rbxtsc` gap is structural: sloptor runs Microsoft's native, parallel TypeScript compiler instead of the single-threaded JS one. Tune it with `--checkers` and `--builders` ([Building](https://docs.howmanysmall.com/sloptor/guide/building/)).

The [benchmarks page](https://docs.howmanysmall.com/sloptor/benchmarks/) has the per-project tables with CPU, memory, and instruction counts. [Why sloptor](https://docs.howmanysmall.com/sloptor/guide/why/) covers the feature differences, plus the cases where rbxtsgo is the better pick.

## Contributors

<a href="https://github.com/howmanysmall"><img src="https://github.com/howmanysmall.png" width="56" height="56" alt="howmanysmall"></a>
<a href="https://github.com/christopher-buss"><img src="https://github.com/christopher-buss.png" width="56" height="56" alt="christopher-buss"></a>
<a href="https://github.com/uproot"><img src="https://github.com/uproot.png" width="56" height="56" alt="uproot"></a>

Contributions welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE). sloptor builds on [roblox-ts](https://github.com/roblox-ts/roblox-ts) (MIT) and [typescript-go](https://github.com/microsoft/typescript-go) (Apache-2.0). See [credits](https://docs.howmanysmall.com/sloptor/architecture/#credits-and-licenses).
