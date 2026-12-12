# Package management

> **Out of scope** ([roadmap](roadmap.md#out-of-scope)): a package registry is not on the roadmap. Local imports and the bundled standard library cover the first releases.

The `cadlo` CLI should manage Cadlo packages from the first reusable library through deployment. A Cadlo application gets one dependency graph for checking, simulation, and Rust generation. Cargo owns the Rust crate graph that results from code generation and any native adapters.

## Project layout and manifest

A package has a `Cadlo.toml`, source under `src/`, and tests under `tests/`. An application starts at `src/main.cadlo` and a library exposes its public modules from `src/lib.cadlo`.

The CLI currently takes an entry source file and finds the nearest enclosing `Cadlo.toml` when resolving imports.

- `import Helpers` looks for `src/Helpers.cadlo` in the project, or a sibling `Helpers.cadlo` if there is no manifest. The file declares `module Helpers`.
- `import filters.LowPass` looks up `filters = { path = "../filters" }` in `[dependencies]`, then loads `module LowPass` from that dependency's `src/lib.cadlo`.
- `import std.Math` uses the library bundled with the CLI.

Each import binds the module's short name in the importing file. Use qualified calls such as `LowPass.step(state, sample)` to access its public API. The compiler checks the sources together and rejects import cycles. Local path imports work offline. Lockfiles, registry resolution, and package commands below are design work.

This draft manifest includes examples of planned registry and dev dependencies.

```toml
[package]
name = "thermal-demo"
version = "0.1.0"
kind = "app"
cadlo = ">=0.2.0, <0.3.0"
license = "MIT"

[dependencies]
filters = { path = "../filters" }
state-space = { version = "^0.3.0", registry = "control" }

[dev-dependencies]
trace-fixtures = { path = "../trace-fixtures" }

[registries]
control = "https://packages.example.org/index/"
```

Dependency keys are import aliases. Names containing hyphens map to underscores in source, so this application imports the second library as `state_space`. Reject aliases that normalize to the same identifier. A package sees its own direct dependencies through imports. Consumers access transitive packages through public APIs unless they declare them directly. A dev dependency is available for tests and examples. Runtime resolution excludes dev dependencies and their exclusive transitive dependencies.

Follow Cargo's caret semantics for compatible versions. For example, `^0.3.0` means at least `0.3.0` and below `0.4.0`. Record the supported compiler range in every package. Resolve one version per package identity, defined by its canonical source and package name, in the first registry implementation. Incompatible requirements fail with both dependency chains. Stable package identity also lets diagnostics distinguish types exported by identically named packages from different sources. [Cargo version requirements](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#version-requirement-syntax)

## Resolution and reproducibility

| File | Authority |
| --- | --- |
| `Cadlo.toml` | Package metadata, allowed versions, and declared dependency sources |
| `Cadlo.lock` | Exact resolved Cadlo graph with source identities, package versions, immutable Git revisions, and registry artifact checksums |
| Generated `Cargo.toml` and its `Cargo.lock` | Rust workspace, crate dependencies, and exact Rust resolution for the build |

Commit `Cadlo.lock` and, once the generated workspace has external Rust dependencies, its Cargo lockfile. CI uses both in locked mode. Record both lockfile digests, the compiler and Rust toolchain versions, and the target in build provenance. For local path dependencies, the lock records the normalized path and package identity. A reproducible release must take those sources from the same recorded repository revision or a checksummed vendored bundle. Local development can edit them directly.

Prefer the locked graph. Creating a lock or changing a version is an explicit package operation. A missing or inconsistent lock in locked mode is an error. Offline commands use a local content-addressed cache and report any artifact that still needs to be fetched. Ordinary runs with a complete lock and cache do no resolution or network work. The workflow draws on the manifest and lock split in [Cargo](https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html) and [Julia Pkg](https://pkgdocs.julialang.org/v1/toml-files/).

## Proposed commands

| Command | Behavior |
| --- | --- |
| `cadlo new --lib filters` | Scaffold a library with a manifest and an example test |
| `cadlo add filters --path ../filters` | Declare a local dependency and update the Cadlo lock |
| `cadlo add state-space --registry control` | Add a versioned registry dependency and update the Cadlo lock |
| `cadlo update filters` | Re-resolve the requested package and any affected dependencies within their declared constraints |
| `cadlo tree` | Show the selected dependency graph and where each dependency came from |
| `cadlo fetch --locked` | Fill the local cache from the lock without selecting new versions or running dependency code |
| `cadlo prepare` | Check locked libraries ahead of a run and explicitly provision any required native host helpers |
| `cadlo test --locked --offline` | Run package tests against the cached graph without changing resolution or accessing the network |
| `cadlo build --release --locked --offline` | Build from locked, locally available Cadlo and Rust sources |
| `cadlo package` / `cadlo publish` | Check and archive a release locally, then publish it explicitly to a configured registry |

## Pure Cadlo and Rust-backed libraries

**Pure Cadlo libraries** distribute source. The compiler checks their modules and caches typed IR for the evaluator. Edits invalidate affected modules. A release build emits Rust for the same resolved modules. Packages can include conformance traces to verify that both paths preserve public behavior.

**Rust-backed libraries** ship a Cadlo API plus an explicit Rust adapter. Application code imports the Cadlo API as usual. The adapter supplies a typed boundary, supported targets, and effects such as allocation or I/O. Cargo resolves and compiles its Rust dependencies. The release artifact links the adapter. During simulation, the interpreter can call approved native functions through a cached host helper built from the same adapter source and Rust resolution. Its cache key includes the adapter sources, Rust lockfile and toolchain, selected features, host target, and protocol version. Host and deployment builds may select different target-specific crates. Package tests must cover those differences.

Charge the first native build to explicit preparation. Subsequent runs reuse the helper, and edits to Cadlo callers need no rebuild while the adapter inputs stay the same. Call coarse numerical operations across the process boundary and measure that overhead. If the adapter cannot run on the simulator host, raise a diagnostic with the required target. Use an explicit simulator adapter only when the application supplies it and tests its behavior against the target implementation. [Startup and library cache](startup.md)

Inspecting a manifest, resolving dependencies, downloading, and checking declared signatures need only data access. Rust build scripts, procedural macros, and native execution run in the build or execution phase under a separate trust policy. A constrained deployment step accepts only audited foreign effect contracts and supported targets. [AI guardrails](ai-guardrails.md)

Native packages declare supported target triples or target families, runtime requirements, and optional device backends. Validate the selected graph and Cargo features for each target build. A package that adds a hosted GPU adapter can still expose a portable CPU subset if its hosted dependencies stay outside the bare-metal graph. [Target strategy](targets.md)

## Registry and delivery sequence

1. **0.2 local packages.** Use local path dependencies, a resolved lock, and direct package imports. Extract a pure Cadlo library from the control example. An application must pass interpreted and generated-Rust replay with the same locked library. Reject dependency cycles and test a change to the library without recompiling Rust for interactive use.
2. **Versioned sources.** Add Git dependencies pinned to full revisions, followed by a read-only registry index with immutable versioned archives and checksums. Registry identity is explicit and resolution never falls back to another source on a missing package. Cache archives for offline builds and test a locked build against a registry with a newer version available.
3. **Rust adapters and publishing.** Prove the shared native adapter path with one numerical package and run parity tests on supported hosts and targets. Add explicit publishing and yanking after the package format is stable. Yanking excludes a version from new resolutions while keeping existing lockfiles usable and surfacing a diagnostic. Start with a configured registry or an index hosted in Git. A public package service can come later. [Cargo registries](https://doc.rust-lang.org/cargo/reference/registries.html)
