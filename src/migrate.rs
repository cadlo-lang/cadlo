//! Recognize the 0.1 syntax and rewrite it to the current one.
//!
//! Cadlo 0.1 closed bodies with `end`, wrote `function`, `x::T` and
//! `Vec{F64, 3}`. The parser rejects those constructs, and
//! `legacy_diagnostics` reports each one with the line as it should read.
//! `migrate_source` applies the same rewrites, which is what
//! `cadlo fmt --migrate` runs. Both come from one analysis, so a diagnostic
//! never promises a rewrite the migration does not make.

use crate::syntax::{self, Diagnostic, Kind, Span, Token};

/// Closing lines of match arms, ahead of the line they precede.
const RANK_LINE: u8 = 0;
/// Extra indentation at the start of a line.
const RANK_SHIFT: u8 = 1;
/// Replacement of a token or of the gap around one.
const RANK_TOKEN: u8 = 2;
/// Text inserted after a token.
const RANK_AFTER: u8 = 3;

/// Indentation added per enclosing `match`: arms move one level inside it.
const INDENT: usize = 4;

struct Edit {
    start: usize,
    end: usize,
    text: String,
    rank: u8,
}

struct Finding {
    span: Span,
    message: String,
}

#[derive(Default)]
struct Analysis {
    edits: Vec<Edit>,
    findings: Vec<Finding>,
    errors: Vec<Finding>,
}

enum Opener {
    Block(&'static str),
    Match { header_line: usize, arms: usize },
}

struct MatchRegion {
    header_line: usize,
    end_line: usize,
}

/// A 0.1 source has at least one construct the current syntax lacks.
fn is_legacy(tokens: &[Token<'_>]) -> bool {
    tokens
        .iter()
        .enumerate()
        .any(|(index, token)| match token.kind {
            Kind::Function
            | Kind::LegacyRecord
            | Kind::ElseIf
            | Kind::Case
            | Kind::End
            | Kind::TypeSep => true,
            Kind::LeftBrace => type_brace(tokens, index),
            _ => false,
        })
}

/// `Vec{` and `List{` with the brace touching the name: the 0.1 type syntax.
fn type_brace(tokens: &[Token<'_>], index: usize) -> bool {
    index > 0
        && matches!(tokens[index - 1].kind, Kind::Name("Vec" | "List"))
        && tokens[index - 1].span.end == tokens[index].span.start
}

/// Diagnostics for every 0.1 construct in the source, each with its rewrite.
pub(crate) fn legacy_diagnostics(source: &str, tokens: &[Token<'_>]) -> Vec<Diagnostic> {
    if !is_legacy(tokens) {
        return Vec::new();
    }
    let analysis = analyze(source, tokens);
    let mut diagnostics = Vec::new();
    if let Some(first) = analysis.findings.first().or(analysis.errors.first()) {
        diagnostics.push(Diagnostic::new(
            "E0010",
            first.span,
            "this source uses the 0.1 syntax; `cadlo fmt --migrate <path>` rewrites it",
        ));
    }
    diagnostics.extend(
        analysis
            .findings
            .into_iter()
            .map(|finding| Diagnostic::new("E0011", finding.span, finding.message)),
    );
    diagnostics.extend(
        analysis
            .errors
            .into_iter()
            .map(|finding| Diagnostic::new("E0012", finding.span, finding.message)),
    );
    diagnostics
}

/// Rewrite an older source to the current syntax. `Ok(None)` means it already uses it.
///
/// Two stages, each a no-op on source it does not apply to, so running the migration twice
/// changes nothing: the 0.1 rewrite (`end`, `function`, `x::T`, `Vec{F64, 3}`), then the upgrade
/// of 0.2 and 0.3 sources (`connect a -> b` to `connect a to b`, `#` comments to `//`).
pub fn migrate_source(path: &str, source: &str) -> Result<Option<String>, String> {
    let (tokens, lexical) = syntax::lex(source);
    if let Some(error) = lexical.first() {
        return Err(error.render(path, source));
    }
    let legacy = if is_legacy(&tokens) {
        Some(migrate_legacy(path, source, &tokens)?)
    } else {
        None
    };
    let base = legacy.as_deref().unwrap_or(source);
    Ok(upgrade_current(path, base)?.or(legacy))
}

fn migrate_legacy(path: &str, source: &str, tokens: &[Token<'_>]) -> Result<String, String> {
    let mut analysis = analyze(source, tokens);
    if let Some(error) = analysis.errors.first() {
        return Err(
            Diagnostic::new("E0012", error.span, error.message.clone()).render(path, source)
        );
    }
    analysis.edits.sort_by_key(|edit| (edit.start, edit.rank));
    let mut output = String::with_capacity(source.len() + source.len() / 8);
    let mut position = 0;
    for edit in &analysis.edits {
        if edit.start < position {
            return Err(format!(
                "{path}: overlapping rewrites near byte {}",
                edit.start
            ));
        }
        output.push_str(&source[position..edit.start]);
        output.push_str(&edit.text);
        position = edit.end;
    }
    output.push_str(&source[position..]);
    if let Err(diagnostics) = syntax::parse(&output, 0) {
        let first = &diagnostics[0];
        return Err(format!(
            "{path}: the rewrite is not valid Cadlo; please report this\n{}",
            first.render(path, &output)
        ));
    }
    Ok(output)
}

/// The arrow of each `connect` and the `#` that starts each comment, outside strings.
fn upgrade_current(path: &str, source: &str) -> Result<Option<String>, String> {
    let (tokens, lexical) = syntax::lex(source);
    if let Some(error) = lexical.first() {
        return Err(error.render(path, source));
    }
    let mut edits: Vec<(usize, usize, &str)> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if matches!(tokens[index].kind, Kind::Connect) {
            let mut end = index + 1;
            while end < tokens.len() && !matches!(tokens[end].kind, Kind::Newline | Kind::Arrow) {
                end += 1;
            }
            if end < tokens.len() && matches!(tokens[end].kind, Kind::Arrow) {
                edits.push((tokens[end].span.start, tokens[end].span.end, "to"));
            }
            index = end;
        }
        index += 1;
    }
    let mut in_string = false;
    let mut escaped = false;
    let mut start = 0;
    while start < source.len() {
        let byte = source.as_bytes()[start];
        match byte {
            b'\n' => in_string = false,
            b'"' if !in_string => in_string = true,
            b'"' if !escaped => in_string = false,
            b'#' if !in_string => {
                edits.push((start, start + 1, "//"));
                start += source[start..].find('\n').unwrap_or(source.len() - start);
                continue;
            }
            b'/' if !in_string && source.as_bytes().get(start + 1) == Some(&b'/') => {
                start += source[start..].find('\n').unwrap_or(source.len() - start);
                continue;
            }
            _ => {}
        }
        escaped = in_string && byte == b'\\' && !escaped;
        start += 1;
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.sort_by_key(|edit| edit.0);
    let mut output = String::with_capacity(source.len() + edits.len());
    let mut position = 0;
    for (from, to, text) in edits {
        output.push_str(&source[position..from]);
        output.push_str(text);
        position = to;
    }
    output.push_str(&source[position..]);
    if let Err(diagnostics) = syntax::parse(&output, 0) {
        return Err(format!(
            "{path}: the rewrite is not valid Cadlo; please report this\n{}",
            diagnostics[0].render(path, &output)
        ));
    }
    Ok(Some(output))
}

fn analyze(source: &str, tokens: &[Token<'_>]) -> Analysis {
    let line_starts = line_starts(source);
    let line_of = |offset: usize| line_starts.partition_point(|&start| start <= offset) - 1;
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut analysis = Analysis::default();
    let mut stack: Vec<(Opener, Span)> = Vec::new();
    let mut regions = Vec::new();
    // Lines that close a match arm before them, with extra indentation.
    let mut closers: Vec<(usize, usize)> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        match tokens[index].kind {
            Kind::Newline => {
                index += 1;
                continue;
            }
            Kind::Eof => break,
            _ => {}
        }
        let first = index;
        let last = logical_line_end(tokens, first);
        index = last + 1;
        let before = analysis.edits.len();
        let span = Span {
            start: tokens[first].span.start,
            end: tokens[last].span.end,
        };
        let head = match tokens[first].kind {
            Kind::Export
                if matches!(tokens.get(first + 1).map(|t| t.kind), Some(Kind::Function)) =>
            {
                Kind::Function
            }
            kind => kind,
        };
        let open_block = |analysis: &mut Analysis| {
            analysis.edits.push(Edit {
                start: span.end,
                end: span.end,
                text: " {".into(),
                rank: RANK_AFTER,
            });
        };
        if !matches!(head, Kind::Case) {
            inline_rewrites(tokens, first, last, &mut analysis.edits);
        }
        let mut note = None;
        match head {
            Kind::Function => {
                stack.push((Opener::Block("function"), span));
                open_block(&mut analysis);
            }
            Kind::Module => {
                stack.push((Opener::Block("module"), span));
                open_block(&mut analysis);
            }
            Kind::Record | Kind::LegacyRecord => {
                stack.push((Opener::Block("struct"), span));
                open_block(&mut analysis);
            }
            Kind::Enum => {
                stack.push((Opener::Block("enum"), span));
                open_block(&mut analysis);
            }
            Kind::If => {
                stack.push((Opener::Block("if"), span));
                open_block(&mut analysis);
            }
            Kind::For => {
                stack.push((Opener::Block("for"), span));
                open_block(&mut analysis);
            }
            Kind::Match => {
                stack.push((
                    Opener::Match {
                        header_line: line_of(span.start),
                        arms: 0,
                    },
                    span,
                ));
                open_block(&mut analysis);
            }
            Kind::ElseIf => {
                if !matches!(stack.last(), Some((Opener::Block("if"), _))) {
                    analysis.errors.push(Finding {
                        span,
                        message: "`elseif` outside an `if` block".into(),
                    });
                }
                analysis
                    .edits
                    .push(replace(tokens[first].span, "} else if"));
                open_block(&mut analysis);
            }
            Kind::Else => {
                if !matches!(stack.last(), Some((Opener::Block("if"), _))) {
                    analysis.errors.push(Finding {
                        span,
                        message: "`else` outside an `if` block".into(),
                    });
                }
                analysis.edits.push(replace(tokens[first].span, "} else {"));
            }
            Kind::Case => match stack.last_mut() {
                Some((Opener::Match { arms, .. }, _)) if last > first => {
                    *arms += 1;
                    if *arms > 1 {
                        closers.push((line_of(span.start), 0));
                    }
                    let pattern = &source[tokens[first + 1].span.start..span.end];
                    analysis.edits.push(Edit {
                        start: span.start,
                        end: span.end,
                        text: format!("{pattern} => {{"),
                        rank: RANK_TOKEN,
                    });
                    note = Some("close each match arm with `}`");
                }
                _ => analysis.errors.push(Finding {
                    span,
                    message: "`case` needs a pattern and a `match` block around it".into(),
                }),
            },
            Kind::End => match stack.pop() {
                None => analysis.errors.push(Finding {
                    span,
                    message: "`end` closes nothing".into(),
                }),
                Some((opener, _)) => {
                    analysis.edits.push(replace(tokens[first].span, "}"));
                    if let Opener::Match { header_line, arms } = opener {
                        let end_line = line_of(span.start);
                        regions.push(MatchRegion {
                            header_line,
                            end_line,
                        });
                        if arms > 0 {
                            closers.push((end_line, INDENT));
                        }
                    }
                }
            },
            _ => {}
        }
        if analysis.edits.len() > before {
            let mut rewritten = rewrite_range(source, &analysis.edits[before..], span);
            if let Kind::End = head {
                rewritten = "}".into();
            }
            analysis.findings.push(Finding {
                span,
                message: match note {
                    Some(note) => format!("write `{rewritten}`, and {note}"),
                    None => format!("write `{rewritten}`"),
                },
            });
        }
    }
    for (opener, span) in stack {
        let name = match opener {
            Opener::Block(name) => name,
            Opener::Match { .. } => "match",
        };
        analysis.errors.push(Finding {
            span,
            message: format!("this `{name}` block has no `end`"),
        });
    }
    // Arms sit one level inside their `match`, so every line between the
    // header and the `end` moves right by one indent per enclosing match.
    let shift = |line: usize| {
        INDENT
            * regions
                .iter()
                .filter(|region| region.header_line < line && line < region.end_line)
                .count()
    };
    for line in 0..line_starts.len() {
        let start = line_starts[line];
        let end = line_starts.get(line + 1).copied().unwrap_or(source.len());
        if source[start..end].trim().is_empty() {
            continue;
        }
        let amount = shift(line);
        if amount > 0 {
            analysis.edits.push(Edit {
                start,
                end: start,
                text: " ".repeat(amount),
                rank: RANK_SHIFT,
            });
        }
    }
    for (line, extra) in closers {
        let start = line_starts[line];
        let indent: String = source[start..]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        analysis.edits.push(Edit {
            start,
            end: start,
            text: format!("{indent}{}}}{newline}", " ".repeat(shift(line) + extra)),
            rank: RANK_LINE,
        });
    }
    analysis
}

fn replace(span: Span, text: &str) -> Edit {
    Edit {
        start: span.start,
        end: span.end,
        text: text.into(),
        rank: RANK_TOKEN,
    }
}

/// The edits that live inside one logical line: keywords, `::` and type braces.
fn inline_rewrites(tokens: &[Token<'_>], first: usize, last: usize, edits: &mut Vec<Edit>) {
    let mut open_types = 0;
    for index in first..=last {
        let token = tokens[index];
        match token.kind {
            Kind::Function => edits.push(replace(token.span, "fn")),
            Kind::LegacyRecord => edits.push(replace(token.span, "struct")),
            Kind::TypeSep => {
                let next = tokens
                    .get(index + 1)
                    .filter(|next| index < last && next.span.start >= token.span.end);
                match (index > first, next) {
                    (true, Some(next)) => edits.push(Edit {
                        start: tokens[index - 1].span.end,
                        end: next.span.start,
                        text: ": ".into(),
                        rank: RANK_TOKEN,
                    }),
                    _ => edits.push(replace(token.span, ":")),
                }
            }
            Kind::LeftBrace if type_brace(tokens, index) => {
                open_types += 1;
                edits.push(replace(token.span, "<"));
            }
            Kind::RightBrace if open_types > 0 => {
                open_types -= 1;
                edits.push(replace(token.span, ">"));
            }
            _ => {}
        }
    }
}

/// The last token of the logical line that starts at `first`. A newline ends a
/// line unless it sits inside brackets or follows a binary operator.
fn logical_line_end(tokens: &[Token<'_>], first: usize) -> usize {
    let mut depth = 0usize;
    let mut index = first;
    loop {
        match tokens[index].kind {
            Kind::Eof => return index - 1,
            Kind::Newline if depth == 0 && !matches!(tokens[index - 1].kind, Kind::Op(_)) => {
                return index - 1;
            }
            Kind::Open | Kind::LeftBracket | Kind::LeftBrace => depth += 1,
            Kind::Close | Kind::RightBracket | Kind::RightBrace => depth = depth.saturating_sub(1),
            _ => {}
        }
        index += 1;
    }
}

/// The source text of `span` with the given edits applied.
fn rewrite_range(source: &str, edits: &[Edit], span: Span) -> String {
    let mut inside: Vec<&Edit> = edits
        .iter()
        .filter(|edit| {
            edit.rank >= RANK_TOKEN && edit.start >= span.start && edit.start <= span.end
        })
        .collect();
    inside.sort_by_key(|edit| (edit.start, edit.rank));
    let mut text = String::new();
    let mut position = span.start;
    for edit in inside {
        if edit.start < position {
            continue;
        }
        text.push_str(&source[position..edit.start]);
        text.push_str(&edit.text);
        position = edit.end;
    }
    text.push_str(&source[position..span.end]);
    text
}

fn line_starts(source: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .filter(|start| *start < source.len() || *start == 0)
        .collect()
}
