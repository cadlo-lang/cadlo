# AI guardrails

AI assistants can draft algorithms, tests, and explanations. The typed program, reviewed requirements, and recorded test results determine what ships. Guardrails should apply to every source change regardless of who wrote it.

## Compiler and runtime

- Check types, numeric ranges where provable, array shapes, effect boundaries, and state-machine exhaustiveness. Report diagnostics with a stable code, source span, explanation, and actionable fix.
- Check the transitive call graph for functions admitted to a deployment profile, including library and foreign calls. Treat an unknown foreign effect as disallowed in a constrained step until an audited adapter supplies a supported contract.
- Run agent-proposed code in an isolated process with explicit limits on time, memory, and output. Grant filesystem or network access only as needed through explicit adapters. Apply equivalent isolation to generated native code and build scripts.

## Tooling and change review

- Expose proposed CLI commands for machine-readable diagnostics, formatting, simulation, and trace comparison. Ship a versioned language reference and working examples so assistants can target the actual compiler.
- For behavior changes, capture the units, bounds, states, and timing assumptions in reviewed requirements or tests. Use independent expected traces, boundary cases, and failure cases. Keep tests and tolerances reviewable alongside controller changes.
- Restrict unattended workflows to local edits, checks, and simulation. Live I/O and deployment require an explicit operator action outside the agent workflow. Changes to limits, timing, I/O mappings, and fallback behavior need human review.
- Record the source revision, compiler and Rust toolchain versions, dependency lock, hardware target, profile, and validation evidence with each deployment artifact.
