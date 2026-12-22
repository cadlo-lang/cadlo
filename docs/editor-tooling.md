# Editor tooling

> **Roadmap** ([roadmap](roadmap.md#later-conditions-for-embedded-adoption)): the first public release ships VS Code syntax highlighting; the language server below follows later. The VS Code extension can already draw block and state diagrams from the checked source with `Cadlo: Show Diagram`.

Composite block diagrams use elk-rs to lay out the checked signal graph, including the individual input and output ports and orthogonal connection paths. Cadlo renders the resulting geometry as SVG in Rust, together with the compiler's execution-order badges. The CLI and the editor share this renderer, and the JSON view preserves links from diagram elements to their source locations.

Statecharts use the checked state graph, including labelled guarded transitions, transition priorities and compact state action summaries. Global transitions appear as rules above the statechart. A block with explicit states has a statechart icon in its enclosing block diagram. Select the icon to open that child's chart and use the view selector or Back to block diagram button to return. Clicking a state or transition still reveals its source.

Use `cadlo diagram FILE --test "NAME" --json` to draw the checked composition of a named block test and its nested views. This is the same wiring the test executes, including stimulus blocks and the plant.

Build a Language Server Protocol (LSP) server after the first compile-and-replay milestone. The editor, command line, and interpreter should share the same parser, resolver, and type checker. A diagnostic should describe the same error regardless of where the user sees it. [Language Server Protocol specification](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)

## What to build first

| Milestone | Scope |
| --- | --- |
| 0.1 · Compiler foundation | Keep source spans on syntax and typed IR. Use diagnostic codes, a primary range, related ranges when another declaration explains the error, and structured output from `cadlo check`. Recover from simple syntax errors so the checker can still report useful results for other functions. |
| 0.2 · First language server | Track unsaved buffers and report current diagnostics. Add hover with signatures and inferred types, go to definition, and basic scope-aware completion. Support local packages and standard library imports. Ship a small VS Code client and keep the server usable from other LSP editors. |
| After the first server | Add formatting, find references, and rename as syntax and symbol identity stabilize. Surface dimensions and allocation behavior as the checker learns those properties. Put trace inspection and simulation controls in the editor client alongside the language features. |

## Design and acceptance

- Use the same analysis entry point for saved and unsaved source. Let editor buffers override disk contents within the analysis session. Use the existing package lock and local cache; report missing dependencies with a diagnostic.
- For functions with omitted annotations, show inferred argument and result types at a checked call site. At the definition, show the declared signature and allow inspection of known specializations as editor support matures.
- Recheck changed modules and affected dependents. Use document versions to discard stale results after rapid edits. Convert compiler spans to the editor's negotiated position encoding.
- Resolve and check source without invoking Cargo or executing application code. Running a simulation is an explicit action through the toolchain.
- In the thermal workspace, introduce an unsaved type error in one file and confirm the editor points to the same source span and diagnostic code as `cadlo check` once the edit is saved. Fix the error and confirm it clears. Check hover, completion, and definition lookup across a local package. Include a rapid-edit test where earlier results arrive late.
