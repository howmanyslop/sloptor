<h1 align="center">sloptor</h1>

<p align="center"><em>TypeScript to Luau, at native speed.</em></p>

<p align="center">
  <a href="https://github.com/howmanyslop/sloptor/releases/latest"><img src="https://img.shields.io/github/v/release/howmanyslop/sloptor" alt="latest release"></a>
  <a href="https://github.com/howmanyslop/sloptor/actions/workflows/ci.yaml"><img src="https://github.com/howmanyslop/sloptor/actions/workflows/ci.yaml/badge.svg" alt="ci"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT license"></a>
</p>

sloptor is a native TypeScript-to-Luau compiler for Roblox, written in Rust. It's a faster replacement for `rbxtsc`, the [roblox-ts](https://roblox-ts.com) compiler, with [Flamework](https://flamework.fireboltofdeath.dev) built in. It ports roblox-ts onto [tsrs](https://github.com/oxc-project/tsrs), a Rust port of [typescript-go](https://github.com/microsoft/typescript-go), with upstream-parity output and verified fork behavior.

sloptor started as a fork of [Coyenn/rotor](https://github.com/Coyenn/rotor), the Go rewrite of roblox-ts, and was called rotor until the rename. That's why the npm package and config file still say `rotor`.

📖 **[Documentation](https://docs.howmanysmall.com/sloptor/)** · 🤝 [Contributing](CONTRIBUTING.md) · 🗺️ [Roadmap](https://docs.howmanysmall.com/sloptor/roadmap/) · 📝 [Changelog](CHANGELOG.md)

## Install

```sh
mise use -g github:howmanyslop/sloptor@2.8.3   # or rokit, aftman, foreman
pnpm add -D @rotor-rbx/rotor                    # or npm, bun, yarn
```

Release archives, source builds, and every other option: [Install](https://docs.howmanysmall.com/sloptor/guide/install/).

## What it does

```sh
sloptor check ./my-game -w     # native TypeScript checking in watch mode
sloptor build ./my-game -w     # compile to Luau with incremental rebuilds
```

- **Compile and check**: compile TypeScript and TSX to Luau using your existing `tsconfig.json`, `@rbxts/*` packages, and supported transformer plugins. [Migrate from rbxtsc](https://docs.howmanysmall.com/sloptor/guide/migrate/).
- **Incremental builds**: watch source files, rebuild affected outputs, and build project references in dependency order.
- **Compiler outputs**: emit Luau, TypeScript declarations, and source maps. Integrate builds through the typed JavaScript `createBuildSession()` API.
- **Compiler extensions**: native Flamework and JECS transforms, plus compile-time [macros](https://docs.howmanysmall.com/sloptor/macros/) such as `$env`, `$file`, and `$keys`.

The public commands are `build`, `check`, `diagnostics`, `lsp`, `clean`, `schema`, `completion`, and `version`. Every command and flag: [Commands](https://docs.howmanysmall.com/sloptor/commands/).

## Benchmarks

Measured on real production rbxts games, with output byte-identical to `rbxtsc` 3.0.0 on the unaffected benchmark surfaces:

| Workload | sloptor |
|----------|------:|
| Full strict typecheck — 222-file production game | **161 ms** |
| Full build — 95-file production game | **355 ms** |
| Incremental watch rebuild — same game | **180 ms** |

The JS toolchain spends longer than this booting Node. The ~10× speedup is structural: sloptor runs Microsoft's native, parallel TypeScript compiler instead of the single-threaded JS one. Tune it with `--checkers` and `--builders` ([Building](https://docs.howmanysmall.com/sloptor/guide/building/)).

### Compared with other roblox-ts compilers

How much faster sloptor is than each tool, as the geometric mean of median wall time over seven projects (1 to 401 files, 40 runs each):

| Scenario | vs `rbxtsc` | vs [rbxtsgo](https://github.com/plasma-node/rbxtsgo) | vs [rbxtsc-rs](https://github.com/michaelmitchell-bit/rbxtsc-rs) |
|----------|------------:|------------:|------------:|
| Cold build | **23.8×** | **1.64×** | **1.17×** |
| No-op rebuild | **24.3×** | **1.40×** | **1.97×** |

sloptor was the fastest tool on every project in both scenarios, and it used the least peak memory on every project. rbxtsc-rs failed every run of the `async` project, so its means cover six projects. Measured with sloptor 3.0.0-beta.6, rbxtsgo 0.1.1, rbxtsc-rs `3f53d66`, and rbxtsc 3.0.0 on an Apple M4 Pro with `--checkers 4`.

The [benchmarks page](https://docs.howmanysmall.com/sloptor/benchmarks/) has the per-project tables with CPU, memory, and instruction counts. [Why sloptor](https://docs.howmanysmall.com/sloptor/guide/why/) covers the feature differences, plus the cases where rbxtsgo is the better pick.

## Contributors

<a href="https://github.com/uproot"><img src="https://github.com/uproot.png" width="56" height="56" alt="uproot"></a>
<a href="https://github.com/Coyenn"><img src="https://github.com/Coyenn.png" width="56" height="56" alt="Coyenn"></a>

Contributions welcome — see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE). sloptor stands on [roblox-ts](https://github.com/roblox-ts/roblox-ts) (MIT) and [typescript-go](https://github.com/microsoft/typescript-go) (Apache-2.0) — see [credits](https://docs.howmanysmall.com/sloptor/architecture/#credits-and-licenses).
