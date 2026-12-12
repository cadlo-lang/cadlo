# Naming

**Cadlo** (CAD-loh) is the language name. It combines cadence and loop, two concepts central to sampled control. The project site is [cadlo-lang.org](https://cadlo-lang.org).

## Tool names

Use `cadlo` for the public CLI at first. `cadlo run`, `cadlo build`, and `cadlo add` cover interpretation, native builds, and package management through the same command. Internally, keep the compiler callable as a Rust library so editors and build tools can use it directly. Cargo remains the Rust backend build tool.

If integrations eventually need a separately installed compiler executable, `cadloc` is a candidate for that role. Keep its invocation contract provisional until those integrations exist. A separate package-manager brand makes sense if it gains an independent audience or release cycle.

## Name checks

Before the first public release, `cadlo` had no exact package on crates.io, npm or PyPI, no language repository on GitHub, and no extension on the Visual Studio Code Marketplace. `cadlo.com` is a parked domain. Availability can change, and broader name clearance is a separate decision.
