# Time to first user code

The default `cadlo run` starts the interpreter. It loads the project's resolved dependencies and reuses their checked intermediate representation (IR) when available. It can parse and type-check new or changed Cadlo code. It does not invoke Cargo, compile native dependencies, or fetch packages as part of starting a prepared project. Native builds are explicit, and the resulting binary can be launched directly.

## What gets reused

| Library | Preparation | Reuse |
| --- | --- | --- |
| Bundled standard library | Check commonly used modules when building a Cadlo release. Ship the checked IR and precompiled Rust primitives and host tools. Keep source available for diagnostics and navigation. | Load only the modules the program needs. An uncommon concrete type or shape may need a new lightweight front-end check. |
| Pure Cadlo package | Use the locked source. Check reachable modules on first use or during an explicit preparation step. Store checked IR and any reusable concrete specializations on disk. | Reuse valid cache entries across process launches and projects with the same package and compatible dependency inputs. Keep recently used modules in memory in the REPL. |
| Rust-backed package or plant adapter | Use a compatible prebuilt helper when supplied, or build it explicitly during package setup. The first implementation can expose this through a proposed `cadlo prepare` command. | Start the cached helper only when required. Reuse an existing helper in a persistent session when its interface permits a clean reset. Report missing preparation before trying to call an unavailable helper. |
| Generated native build | Emit Rust and build with Cargo under an explicit profile and target. Keep stable output paths and leave identical generated files untouched. | Let Cargo reuse compiled dependencies where the build inputs match. Run the final executable directly after building. [Cargo build cache](https://doc.rust-lang.org/cargo/reference/build-cache.html) |

## What invalidates a cache entry

Key module entries by source content, compiler and standard library versions, and the dependency interfaces and semantic settings used to check them. Add concrete argument types and fixed shapes to specialization keys. Track referenced dependency bodies when a result embeds or optimizes against those bodies. An edit that leaves a dependency's public contract intact can reuse unaffected callers' checked IR. Artifact changes that affect target or runtime checks need new validation.

Key native helpers separately by their Rust source and dependency lock, toolchain, host target, selected features, and adapter protocol. Changing a Cadlo caller or a data input need not rebuild the helper. Cache code and interfaces. Initialize each application or simulation with fresh runtime state.

## How to measure it

Measure time from a clean process launch to entry into the first user function, with a marker at function entry. Time the first useful output separately. Record the dependency loading, parse/check, initialization, and native helper startup phases so a regression has a clear place to investigate. Report median and p95 on a named machine.

Use the thermal example and a fixture with several packages, then add a separate end-to-end motor case that includes the plant adapter. Check four scenarios:

1. Fresh install with bundled libraries and an empty project cache.
2. Fresh process with a populated package and IR cache.
3. Warm session after editing a caller. Confirm that unchanged library modules and native helpers are reused.
4. A second project using the same locked package and concrete signature. Confirm it reuses compatible entries. Change a package interface and confirm affected calls are rechecked.

Instrument these runs to count parsed or checked modules, cache hits, and tool invocations. Verify that a prepared interpreted run starts offline and without Cargo. Report first-time package preparation and optimized native build times separately.
