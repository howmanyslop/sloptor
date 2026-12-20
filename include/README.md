# include/ — roblox-ts runtime library

`RuntimeLib.lua` and `Promise.lua` are copied byte-for-byte from
`reference/roblox-ts/include/`. This fork carries the runtime behavior from
`@isentinel/roblox-ts` 4.0.11, including same-runtime module reload support,
and adds the `using` dispose protocol (`TS.using`, `TS.usingBlock`).
Update all three vendored copies together.
Sloptor-only runtime additions go between `-- SLOPTOR EXTENSION BEGIN: <reason>`
and `-- SLOPTOR EXTENSION END` lines; the `include_files_match_fork` test
ignores these blocks when it compares the runtime with the roblox-ts fork.

These are the files `rotor build` writes into a project's include folder
(default `<projectDir>/include`, overridable with `--includePath`, skipped
with `--noInclude`), porting upstream `Project/functions/copyInclude.ts`.

The same bytes are embedded in the rotor binary by `crates/rotor_config/src/includefiles.rs`;
its `embedded_matches_vendored` test fails if the embedded copy and these files
ever drift.
