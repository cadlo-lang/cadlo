# Parser design

Start with a handwritten lexer and a handwritten, token-based parser in Rust. Use recursive descent for declarations, statements, blocks, and type annotations. Use a Pratt parser, which assigns precedence to prefix, infix, and postfix operators, for expressions.

The first parser produces a span-bearing AST directly. An AST keeps semantic syntax such as calls, field access, operators, and branches. A lossless concrete syntax tree (CST) would also represent every token, delimiter, space, and comment in its syntactic context. Retain the source text and token ranges separately from the AST so editor features can reuse them. Introduce a lossless CST and lower it to the same AST if source-preserving formatting or structural edits need it. [Full compiler pipeline](compiler.md#from-source-to-execution)

Give each major grammar rule a small parser function. The expression parser handles precedence and associativity in one place. Calls and field access bind more tightly than arithmetic and comparisons. Keep a compact grammar and precedence reference next to the implementation. Parse names and type syntax without resolving their meanings.

## Why start handwritten

Cadlo has a small initial grammar and needs useful diagnostics during incomplete edits. A token cursor gives the parser explicit control over which token triggered an error, where a missing token belongs, and how to continue. A combinator framework such as `nom` can parse this grammar too. Cadlo would still need to design block recovery, precedence, whitespace-sensitive array syntax, and partial syntax trees. Consider combinators separately if a self-contained parser needs the fast or streaming input primitives `nom` provides. [nom project](https://github.com/rust-bakery/nom)

## Source and editor behavior

- Preserve newlines and whether tokens are separated by whitespace. Keep comments and trivia available alongside the tree for a future formatter. Use UTF-8 byte ranges internally and let the language server convert them to the editor's position encoding.
- On a malformed statement, emit a diagnostic and an error node, then synchronize at a statement boundary or the closing `}` of the current block. Preserve enclosing delimiters for their owning parser. Each recovery must consume input or return to its caller.
- Return partial syntax and diagnostics to the editor. Only valid syntax reaches the normal execution pipeline. Begin by reparsing the edited file and measure before designing an incremental parser.

## First scope

1. Parse the [thermal controller](../examples/thermal/control.cadlo). Cover `block`, `param`, `calibration`, `input`, `output`, `var`, `step`, `export … every`, `struct`, exported and ordinary functions, annotations, calls, field access, assignments, `if … else if … else { … }`, and tuple returns. A block with states also parses `initial state`, `terminal state`, `entry`, `during`, `exit`, `if <guard> -> <State>`, `from any`, and `after`. Functions and blocks parse `T: Real` type parameters, instances parse `PI<F32>` or `PI<Fixed<I32, 16>>`, a block parses a `types { }` map, and `Fixed<I32, 16>(x)` is an explicit conversion. A `calibration` declaration requires a default. A port may declare a range after its type and optional unit, as in `input temperature: T [K] in 273.15..573.15`.
2. Verify AST shape and source spans for representative expressions, plus recovery on an incomplete condition, a missing closing parenthesis, and a missing `}`. Include a later declaration that still parses after a recoverable error.
3. Grow into the [numerical examples](../examples/numerical-comparison/README.md). Define and test how line breaks and spaces separate entries in matrix literals, how decimal points interact with dotted operators, and how range syntax differs from a type annotation. Keep behavior aligned with Julia for the supported subset and document deliberate differences. [Julia array literals](https://docs.julialang.org/en/v1/manual/arrays/)
