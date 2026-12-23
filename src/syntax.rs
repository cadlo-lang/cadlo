use std::mem::discriminant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: &'static str,
    pub span: Span,
    pub message: String,
    pub warning: bool,
}

impl Diagnostic {
    pub fn new(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            span,
            message: message.into(),
            warning: false,
        }
    }

    pub fn warning(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            span,
            message: message.into(),
            warning: true,
        }
    }

    pub fn render(&self, path: &str, source: &str) -> String {
        let prefix = &source[..self.span.start];
        let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
        let column = prefix.rsplit('\n').next().unwrap().chars().count() + 1;
        let line_text = source[self.span.start - prefix.rsplit('\n').next().unwrap().len()..]
            .split('\n')
            .next()
            .unwrap()
            .trim_end_matches('\r');
        let width = source[self.span.start..self.span.end]
            .split('\n')
            .next()
            .unwrap()
            .trim_end_matches('\r')
            .chars()
            .count()
            .max(1);
        format!(
            "{path}:{line}:{column}: {}[{}]: {}\n  {line_text}\n  {}{}",
            if self.warning { "warning" } else { "error" },
            self.code,
            self.message,
            " ".repeat(column - 1),
            "^".repeat(width)
        )
    }
}

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// A physical unit written in brackets, such as `[K]` or `[W/K]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnitAnn {
    pub text: String,
    pub span: Span,
}

impl Name {
    fn append(&mut self, segment: &Self) {
        self.text.push('.');
        self.text.push_str(&segment.text);
        self.span.end = segment.span.end;
    }
}

#[derive(Clone, Debug)]
pub struct File {
    pub root: Scope,
    pub modules: Vec<Module>,
    pub imports: Vec<Import>,
}

#[derive(Clone, Debug)]
pub struct Import {
    pub package: Option<Name>,
    pub module: Name,
}

#[derive(Clone, Debug)]
pub struct Module {
    pub name: Name,
    pub scope: Scope,
}

#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub records: Vec<Record>,
    pub enums: Vec<Enum>,
    pub constants: Vec<(Name, Expr)>,
    pub functions: Vec<Function>,
    pub blocks: Vec<Block>,
    pub tests: Vec<Test>,
    pub exports: Vec<ExportBlock>,
    pub public: Vec<Name>,
    pub period: Option<Period>,
}

#[derive(Clone, Debug)]
pub struct Period {
    pub span: Span,
    pub value: Expr,
}

/// A block definition name, its type arguments and its parameter bindings.
type UsageTail = (Name, Vec<TypeRef>, Vec<(Option<Name>, Expr)>);

#[derive(Clone, Debug)]
pub struct ExportBlock {
    /// The usage name, such as `controller` in `export block controller: Controller every 1 ms`.
    pub name: Name,
    /// The block definition, its type arguments and its parameter bindings.
    pub ty: Name,
    pub type_args: Vec<TypeRef>,
    pub arguments: Vec<(Option<Name>, Expr)>,
    pub period: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TypeParam {
    pub name: Name,
    pub bound: Name,
    /// The type used when a usage gives no argument: `<T: Real = F64>`.
    pub default: Option<TypeRef>,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub name: Name,
    pub type_params: Vec<TypeParam>,
    /// The type arguments a generic definition was specialized with, by parameter name and as
    /// written (`Signal` and `Fixed<I32, 16>`); empty for a block that was never generic.
    pub type_bindings: Vec<(String, String)>,
    pub params: Vec<Port>,
    pub calibrations: Vec<Port>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub vars: Vec<Port>,
    pub instances: Vec<Instance>,
    pub connections: Vec<Connect>,
    pub init: Option<Vec<Stmt>>,
    pub step: Option<Vec<Stmt>>,
    pub states: Vec<State>,
    pub any_transitions: Vec<TransitionChain>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct State {
    pub name: Name,
    pub initial: bool,
    pub terminal: bool,
    pub entry: Option<Vec<Stmt>>,
    pub during: Option<Vec<Stmt>>,
    pub exit: Option<Vec<Stmt>>,
    pub transitions: Vec<TransitionChain>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TransitionChain {
    pub arms: Vec<Transition>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Transition {
    pub guard: Expr,
    pub target: Name,
    pub action: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Port {
    pub name: Name,
    pub ty: TypeRef,
    pub unit: Option<UnitAnn>,
    pub range: Option<(Expr, Expr)>,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub name: Name,
    pub ty: Name,
    pub type_args: Vec<TypeRef>,
    pub arguments: Vec<(Option<Name>, Expr)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Connect {
    pub source: Name,
    pub destination: Name,
    pub span: Span,
}

/// A finite experiment: function checks, or a block run judged by assertions.
#[derive(Clone, Debug)]
pub struct Test {
    pub name: String,
    pub span: Span,
    pub items: Vec<TestItem>,
}

#[derive(Clone, Debug)]
pub enum TestItem {
    Statement(Stmt),
    Instance(Instance),
    Connect(Connect),
    Run {
        period: Expr,
        duration: Expr,
        span: Span,
    },
    Assert(Assertion),
}

#[derive(Clone, Debug)]
pub struct Assertion {
    pub form: AssertForm,
    pub predicate: Expr,
    pub span: Span,
    /// The assertion as written, on one line, for a failure report.
    pub text: String,
}

#[derive(Clone, Debug)]
pub enum AssertForm {
    Once,
    Always,
    Never,
    Eventually { by: Expr },
    AfterAlways { after: Expr },
    At { time: Expr },
}

#[derive(Clone, Debug)]
pub struct Enum {
    pub name: Name,
    pub variants: Vec<(Name, Vec<TypeRef>)>,
}

#[derive(Clone, Debug)]
pub struct Record {
    pub name: Name,
    pub fields: Vec<(Name, TypeRef)>,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: Name,
    pub exported: bool,
    pub type_params: Vec<TypeParam>,
    pub parameters: Vec<(Name, TypeRef)>,
    pub result: TypeRef,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum TypeRef {
    Named(Name),
    Apply(Name, Vec<TypeRef>),
    Tuple(Vec<TypeRef>),
    Vector(Box<TypeRef>, usize),
    Matrix(Box<TypeRef>, usize, usize),
    List(Box<TypeRef>),
    Fixed { word: Name, frac: u32, span: Span },
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Assign(Vec<Name>, Expr),
    Evaluate(Expr),
    For {
        index: Name,
        first: Expr,
        last: Expr,
        body: Vec<Stmt>,
    },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        otherwise: Vec<Stmt>,
    },
    Match {
        value: Expr,
        arms: Vec<MatchArm>,
    },
    Return(Expr),
    Assert(Expr),
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub ty: Name,
    pub variant: Name,
    pub bindings: Vec<Name>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn path(&self) -> Option<Name> {
        let mut parts = Vec::new();
        let mut value = self;
        while let ExprKind::Unit(inner, _) = &value.kind {
            value = inner;
        }
        while let ExprKind::Field(base, name) = &value.kind {
            parts.push(name.text.as_str());
            value = base;
        }
        let ExprKind::Name(name) = &value.kind else {
            return None;
        };
        parts.push(&name.text);
        parts.reverse();
        Some(Name {
            text: parts.join("."),
            span: self.span,
        })
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Name(Name),
    Bool(bool),
    I64(i64),
    F32(f32),
    F64(f64),
    String(String),
    Duration(i64),
    Unit(Box<Expr>, UnitAnn),
    Tuple(Vec<Expr>),
    Vector(Vec<Expr>),
    Matrix(Vec<Vec<Expr>>),
    Index(Box<Expr>, Box<Expr>),
    Field(Box<Expr>, Name),
    Call(Name, Vec<(Option<Name>, Expr)>),
    Convert(TypeRef, Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    After(Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Approx {
        left: Box<Expr>,
        right: Box<Expr>,
        tolerance: Box<Expr>,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum Unary {
    Not,
    Neg,
}

#[derive(Clone, Copy, Debug)]
pub enum Binary {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    /// `.*` and `./`: element by element, for vectors and matrices of one shape.
    ElMul,
    ElDiv,
}

/// Tokens of the Cadlo lexer.
///
/// `Function`, `LegacyRecord`, `ElseIf`, `Case`, `End` and `TypeSep` belong to
/// the 0.1 syntax. The lexer still produces them so the parser can report each
/// 0.1 construct with its rewrite and `cadlo fmt --migrate` can rewrite it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind<'a> {
    Name(&'a str),
    Number(&'a str),
    String(&'a str),
    True,
    False,
    Record,
    LegacyRecord,
    Import,
    Module,
    Public,
    Enum,
    Const,
    Period,
    Export,
    Block,
    Connect,
    Test,
    Assert,
    Fn,
    Function,
    Return,
    If,
    For,
    In,
    ElseIf,
    Else,
    Match,
    Case,
    End,
    Newline,
    Eof,
    Invalid,
    Open,
    Close,
    LeftBracket,
    RightBracket,
    LeftBrace,
    RightBrace,
    Comma,
    Semicolon,
    Dot,
    TypeSep,
    Colon,
    Arrow,
    FatArrow,
    Assign,
    Not,
    Approx,
    Caret,
    /// `+=`, `-=`, `*=` and `/=`.
    OpAssign(Binary),
    Op(Binary),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind<'a>,
    pub(crate) span: Span,
}

pub(crate) fn lex(source: &str) -> (Vec<Token<'_>>, Vec<Diagnostic>) {
    let mut tokens = Vec::new();
    let mut diagnostics = Vec::new();
    let mut cursor = 0;
    while cursor < source.len() {
        let start = cursor;
        let mut chars = source[cursor..].chars();
        let ch = chars.next().unwrap();
        cursor += ch.len_utf8();
        let kind = match ch {
            '\n' => Kind::Newline,
            ch if ch.is_whitespace() => continue,
            // `//` is the comment; `#` is still read, and `cadlo fmt --migrate` rewrites it.
            '#' => {
                cursor += source[cursor..].find('\n').unwrap_or(source.len() - cursor);
                continue;
            }
            '/' if source[cursor..].starts_with('/') => {
                cursor += source[cursor..].find('\n').unwrap_or(source.len() - cursor);
                continue;
            }
            ch if ch.is_ascii_alphabetic() || ch == '_' => {
                while source
                    .as_bytes()
                    .get(cursor)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    cursor += 1;
                }
                match &source[start..cursor] {
                    "true" => Kind::True,
                    "false" => Kind::False,
                    "struct" => Kind::Record,
                    "record" => Kind::LegacyRecord,
                    "import" => Kind::Import,
                    "module" => Kind::Module,
                    "public" => Kind::Public,
                    "enum" => Kind::Enum,
                    "const" => Kind::Const,
                    "period" => Kind::Period,
                    "export" => Kind::Export,
                    "block" => Kind::Block,
                    "connect" => Kind::Connect,
                    "test" => Kind::Test,
                    "assert" => Kind::Assert,
                    "fn" => Kind::Fn,
                    "function" => Kind::Function,
                    "return" => Kind::Return,
                    "if" => Kind::If,
                    "for" => Kind::For,
                    "in" => Kind::In,
                    "elseif" => Kind::ElseIf,
                    "else" => Kind::Else,
                    "match" => Kind::Match,
                    "case" => Kind::Case,
                    "end" => Kind::End,
                    name => Kind::Name(name),
                }
            }
            ch if ch.is_ascii_digit() => {
                let bytes = source.as_bytes();
                while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
                    cursor += 1;
                }
                if bytes.get(cursor) == Some(&b'.')
                    && bytes.get(cursor + 1).is_some_and(u8::is_ascii_digit)
                {
                    cursor += 1;
                    while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
                        cursor += 1;
                    }
                }
                if matches!(bytes.get(cursor), Some(b'e' | b'E')) {
                    cursor += 1;
                    if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
                        cursor += 1;
                    }
                    while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
                        cursor += 1;
                    }
                }
                Kind::Number(&source[start..cursor])
            }
            '"' => {
                let mut escaped = false;
                let mut closed = false;
                for next in source[cursor..].chars() {
                    if next == '\n' || next == '\r' {
                        break;
                    }
                    cursor += next.len_utf8();
                    if next == '"' && !escaped {
                        closed = true;
                        break;
                    }
                    escaped = next == '\\' && !escaped;
                }
                if closed {
                    Kind::String(&source[start + 1..cursor - 1])
                } else {
                    diagnostics.push(Diagnostic::new(
                        "E0004",
                        Span { start, end: cursor },
                        "unterminated string literal",
                    ));
                    Kind::Invalid
                }
            }
            _ => {
                let pair = match (ch, chars.next()) {
                    (':', Some(':')) => Some(Kind::TypeSep),
                    ('-', Some('>')) => Some(Kind::Arrow),
                    ('=', Some('>')) => Some(Kind::FatArrow),
                    ('<', Some('=')) => Some(Kind::Op(Binary::Le)),
                    ('>', Some('=')) => Some(Kind::Op(Binary::Ge)),
                    ('=', Some('=')) => Some(Kind::Op(Binary::Eq)),
                    ('!', Some('=')) => Some(Kind::Op(Binary::Ne)),
                    ('~', Some('=')) => Some(Kind::Approx),
                    ('+', Some('=')) => Some(Kind::OpAssign(Binary::Add)),
                    ('-', Some('=')) => Some(Kind::OpAssign(Binary::Sub)),
                    ('*', Some('=')) => Some(Kind::OpAssign(Binary::Mul)),
                    ('/', Some('=')) => Some(Kind::OpAssign(Binary::Div)),
                    ('.', Some('*')) => Some(Kind::Op(Binary::ElMul)),
                    ('.', Some('/')) => Some(Kind::Op(Binary::ElDiv)),
                    ('&', Some('&')) => Some(Kind::Op(Binary::And)),
                    ('|', Some('|')) => Some(Kind::Op(Binary::Or)),
                    _ => None,
                };
                if let Some(kind) = pair {
                    cursor += 1;
                    kind
                } else {
                    match ch {
                        '(' => Kind::Open,
                        ')' => Kind::Close,
                        '[' => Kind::LeftBracket,
                        ']' => Kind::RightBracket,
                        '{' => Kind::LeftBrace,
                        '}' => Kind::RightBrace,
                        ',' => Kind::Comma,
                        ';' => Kind::Semicolon,
                        ':' => Kind::Colon,
                        '.' => Kind::Dot,
                        '=' => Kind::Assign,
                        '!' => Kind::Not,
                        '<' => Kind::Op(Binary::Lt),
                        '>' => Kind::Op(Binary::Gt),
                        '+' => Kind::Op(Binary::Add),
                        '-' => Kind::Op(Binary::Sub),
                        '*' => Kind::Op(Binary::Mul),
                        '/' => Kind::Op(Binary::Div),
                        '^' => Kind::Caret,
                        _ => {
                            diagnostics.push(Diagnostic::new(
                                "E0001",
                                Span { start, end: cursor },
                                format!("unexpected character {ch:?}"),
                            ));
                            Kind::Invalid
                        }
                    }
                }
            }
        };
        tokens.push(Token {
            kind,
            span: Span { start, end: cursor },
        });
    }
    tokens.push(Token {
        kind: Kind::Eof,
        span: Span {
            start: cursor,
            end: cursor,
        },
    });
    (tokens, diagnostics)
}

pub fn parse(source: &str, offset: usize) -> Result<File, Vec<Diagnostic>> {
    let (mut tokens, mut diagnostics) = lex(source);
    let legacy = crate::migrate::legacy_diagnostics(source, &tokens);
    if !legacy.is_empty() {
        diagnostics.extend(legacy);
        for diagnostic in &mut diagnostics {
            diagnostic.span.start += offset;
            diagnostic.span.end += offset;
        }
        return Err(diagnostics);
    }
    for token in &mut tokens {
        token.span.start += offset;
        token.span.end += offset;
    }
    for diagnostic in &mut diagnostics {
        diagnostic.span.start += offset;
        diagnostic.span.end += offset;
    }
    Parser {
        source,
        offset,
        tokens,
        cursor: 0,
        depth: 0,
        matrix_entries: false,
        diagnostics,
    }
    .file()
}

struct Parser<'a> {
    source: &'a str,
    /// What `parse` added to every span, so a span indexes `source` after taking it off.
    offset: usize,
    tokens: Vec<Token<'a>>,
    cursor: usize,
    depth: usize,
    /// Inside `[ ... ]` outside any parentheses: `a -b` is two entries, `a - b` a subtraction.
    matrix_entries: bool,
    diagnostics: Vec<Diagnostic>,
}

type Parsed<T> = Result<T, Diagnostic>;

impl<'a> Parser<'a> {
    fn token(&self) -> Token<'a> {
        self.tokens[self.cursor]
    }

    fn at(&self, kind: Kind<'_>) -> bool {
        discriminant(&self.token().kind) == discriminant(&kind)
    }

    fn take(&mut self) -> Token<'a> {
        let token = self.token();
        if !self.at(Kind::Eof) {
            self.cursor += 1;
        }
        token
    }

    fn eat(&mut self, kind: Kind<'_>) -> bool {
        if !self.at(kind) {
            return false;
        }
        self.take();
        true
    }

    fn expect(&mut self, kind: Kind<'_>, description: &str) -> Parsed<Token<'a>> {
        if self.at(kind) {
            Ok(self.take())
        } else {
            Err(self.expected(description))
        }
    }

    fn expected(&self, description: &str) -> Diagnostic {
        Diagnostic::new(
            "E0002",
            self.token().span,
            format!("expected {description}"),
        )
    }

    fn name(&mut self) -> Parsed<Name> {
        let token = self.expect(Kind::Name(""), "an identifier")?;
        let Kind::Name(text) = token.kind else {
            unreachable!()
        };
        Ok(Name {
            text: text.into(),
            span: token.span,
        })
    }

    fn lines(&mut self) {
        while self.eat(Kind::Newline) {}
    }

    fn at_op(&self, op: Binary) -> bool {
        matches!(self.token().kind, Kind::Op(found) if discriminant(&found) == discriminant(&op))
    }

    fn eat_op(&mut self, op: Binary) -> bool {
        if !self.at_op(op) {
            return false;
        }
        self.take();
        true
    }

    /// End of a statement or declaration: a newline or `;`. A closing brace or
    /// the end of the file also ends the last one in a body.
    fn line_end(&mut self) -> Parsed<()> {
        if self.eat(Kind::Semicolon) || self.at(Kind::Newline) {
            self.lines();
            Ok(())
        } else if self.at(Kind::Eof) || self.at(Kind::RightBrace) {
            Ok(())
        } else {
            Err(self.expected("a newline or ';'"))
        }
    }

    /// Separator between struct fields, enum variants and match arms.
    fn separator(&mut self) -> Parsed<()> {
        if self.eat(Kind::Comma) || self.at(Kind::Newline) {
            self.lines();
            Ok(())
        } else if self.at(Kind::RightBrace) {
            Ok(())
        } else {
            Err(self.expected("',' or a newline"))
        }
    }

    fn file(mut self) -> Result<File, Vec<Diagnostic>> {
        let mut file = File {
            root: Scope::default(),
            modules: Vec::new(),
            imports: Vec::new(),
        };
        self.declarations(&mut file.root, Some((&mut file.modules, &mut file.imports)));
        if self.diagnostics.is_empty() {
            Ok(file)
        } else {
            Err(self.diagnostics)
        }
    }

    fn declarations(
        &mut self,
        scope: &mut Scope,
        mut file: Option<(&mut Vec<Module>, &mut Vec<Import>)>,
    ) {
        self.lines();
        while !(self.at(Kind::Eof) || (file.is_none() && self.at(Kind::RightBrace))) {
            let start = self.cursor;
            let declaration = if self.at(Kind::Module) || self.at(Kind::Import) {
                if let Some((modules, imports)) = file.as_mut() {
                    if self.at(Kind::Module) {
                        self.module().map(|module| modules.push(module))
                    } else {
                        self.import().map(|import| imports.push(import))
                    }
                } else {
                    Err(self.expected("a module member"))
                }
            } else if self.at(Kind::Record) {
                self.record().map(|record| scope.records.push(record))
            } else if self.at(Kind::Enum) {
                self.enum_decl().map(|item| scope.enums.push(item))
            } else if self.eat(Kind::Const) {
                self.constant().map(|item| scope.constants.push(item))
            } else if self.at(Kind::Period) {
                self.period().and_then(|period| {
                    if scope.period.is_some() {
                        Err(Diagnostic::new(
                            "E0002",
                            period.span,
                            "a scope declares its sample period once",
                        ))
                    } else {
                        scope.period = Some(period);
                        Ok(())
                    }
                })
            } else if self.at(Kind::Block) {
                self.block_decl().map(|block| scope.blocks.push(block))
            } else if self.at(Kind::Test) {
                self.test_decl().map(|test| scope.tests.push(test))
            } else if self.at(Kind::Export) && !self.at_export_fn() {
                self.export_block().map(|export| scope.exports.push(export))
            } else if self.at(Kind::Export) || self.at(Kind::Fn) {
                self.function()
                    .map(|function| scope.functions.push(function))
            } else if file.is_none() && self.eat(Kind::Public) {
                self.public_names().map(|names| scope.public.extend(names))
            } else {
                Err(self.expected(
                    "a declaration (import, module, struct, enum, const, period, block, test, export, or fn)",
                ))
            };
            if let Err(error) = declaration {
                self.diagnostics.push(error);
                if start == self.cursor {
                    self.take();
                }
                while !(self.at(Kind::Eof)
                    || self.declaration_start()
                    || (file.is_none() && self.at(Kind::RightBrace)))
                {
                    self.take();
                }
            }
            self.lines();
        }
    }

    fn module(&mut self) -> Parsed<Module> {
        self.take();
        let name = self.name()?;
        self.expect(Kind::LeftBrace, "'{' after the module name")?;
        let mut scope = Scope::default();
        self.declarations(&mut scope, None);
        self.expect(Kind::RightBrace, "'}' to close the module")?;
        self.line_end()?;
        Ok(Module { name, scope })
    }

    fn import(&mut self) -> Parsed<Import> {
        self.take();
        let first = self.name()?;
        let import = if self.eat(Kind::Dot) {
            Import {
                package: Some(first),
                module: self.name()?,
            }
        } else {
            Import {
                package: None,
                module: first,
            }
        };
        self.line_end()?;
        Ok(import)
    }

    fn public_names(&mut self) -> Parsed<Vec<Name>> {
        let mut names = vec![self.name()?];
        while self.eat(Kind::Comma) {
            names.push(self.name()?);
        }
        self.line_end()?;
        Ok(names)
    }

    fn declaration_start(&self) -> bool {
        [
            Kind::Module,
            Kind::Import,
            Kind::Public,
            Kind::Record,
            Kind::Enum,
            Kind::Const,
            Kind::Period,
            Kind::Block,
            Kind::Test,
            Kind::Fn,
            Kind::Export,
        ]
        .into_iter()
        .any(|kind| self.at(kind))
    }

    fn record(&mut self) -> Parsed<Record> {
        self.take();
        let name = self.name()?;
        self.expect(Kind::LeftBrace, "'{' after the struct name")?;
        self.lines();
        let mut fields = Vec::new();
        while !self.at(Kind::RightBrace) {
            fields.push(self.typed_name()?);
            self.separator()?;
        }
        self.take();
        self.line_end()?;
        Ok(Record { name, fields })
    }

    fn enum_decl(&mut self) -> Parsed<Enum> {
        self.take();
        let name = self.name()?;
        self.expect(Kind::LeftBrace, "'{' after the enum name")?;
        self.lines();
        let mut variants = Vec::new();
        while !self.at(Kind::RightBrace) {
            let variant = self.name()?;
            let fields = if self.eat(Kind::Open) {
                self.list(Kind::Close, "')'", Self::ty)?
            } else {
                Vec::new()
            };
            variants.push((variant, fields));
            self.separator()?;
        }
        self.take();
        self.line_end()?;
        if variants.is_empty() {
            return Err(Diagnostic::new(
                "E0002",
                name.span,
                "an enum requires at least one variant",
            ));
        }
        Ok(Enum { name, variants })
    }

    fn constant(&mut self) -> Parsed<(Name, Expr)> {
        let name = self.name()?;
        self.expect(Kind::Assign, "'=' after the constant name")?;
        let value = self.expr(0)?;
        self.line_end()?;
        Ok((name, value))
    }

    fn period(&mut self) -> Parsed<Period> {
        let start = self.take().span;
        let value = self.expr(0)?;
        self.line_end()?;
        Ok(Period {
            span: Span {
                start: start.start,
                end: value.span.end,
            },
            value,
        })
    }

    fn typed_name(&mut self) -> Parsed<(Name, TypeRef)> {
        let name = self.name()?;
        self.expect(Kind::Colon, "':' and a type")?;
        Ok((name, self.ty()?))
    }

    fn at_export_fn(&self) -> bool {
        matches!(
            self.tokens.get(self.cursor + 1).map(|token| token.kind),
            Some(Kind::Fn)
        )
    }

    fn export_block(&mut self) -> Parsed<ExportBlock> {
        let start = self.take().span;
        if !self.at(Kind::Block) {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "an export is a block usage: write `export block name: Definition every 1 ms`",
            ));
        }
        self.take();
        let name = self.name()?;
        self.expect(
            Kind::Colon,
            "':' and the block definition after the usage name",
        )?;
        let (ty, type_args, arguments) = self.usage_tail()?;
        let every = self.name()?;
        if every.text != "every" {
            return Err(Diagnostic::new(
                "E0002",
                every.span,
                "expected `every` and a duration, such as `export block hotend: HotendController every 50 ms`",
            ));
        }
        let period = self.expr(0)?;
        self.line_end()?;
        Ok(ExportBlock {
            span: Span {
                start: start.start,
                end: period.span.end,
            },
            name,
            ty,
            type_args,
            arguments,
            period,
        })
    }

    /// The part of a block usage after the colon: `Definition<Types>(parameters)`. The
    /// parentheses are optional when there is nothing to bind.
    fn usage_tail(&mut self) -> Parsed<UsageTail> {
        let ty = self.qualified_name()?;
        let type_args = self.type_args()?;
        let arguments = if self.eat(Kind::Open) {
            self.list(Kind::Close, "')'", Self::argument)?
        } else {
            Vec::new()
        };
        Ok((ty, type_args, arguments))
    }

    fn block_decl(&mut self) -> Parsed<Block> {
        let start = self.take().span;
        if !self.at_name("def")
            || !matches!(
                self.tokens.get(self.cursor + 1).map(|token| token.kind),
                Some(Kind::Name(_))
            )
        {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "a block definition is `block def Name { ... }`; a usage is `block name: Definition`, and a module exports one with `export block name: Definition every 1 ms`",
            ));
        }
        self.take();
        let name = self.name()?;
        let type_params = self.type_params()?;
        self.expect(Kind::LeftBrace, "'{' after the block name")?;
        let mut block = Block {
            name,
            type_params,
            type_bindings: Vec::new(),
            params: Vec::new(),
            calibrations: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            vars: Vec::new(),
            instances: Vec::new(),
            connections: Vec::new(),
            init: None,
            step: None,
            states: Vec::new(),
            any_transitions: Vec::new(),
            span: start,
        };
        self.lines();
        while !self.at(Kind::RightBrace) {
            if self.at_name("param") {
                block.params.push(self.port(true)?);
            } else if self.at_name("calibration") {
                block.calibrations.push(self.calibration()?);
            } else if self.at_name("input") {
                block.inputs.push(self.port(false)?);
            } else if self.at_name("output") {
                block.outputs.push(self.port(true)?);
            } else if self.at_name("var") {
                block.vars.push(self.port(true)?);
            } else if self.at(Kind::Block) {
                block.instances.push(self.instance()?);
            } else if self.at(Kind::Connect) {
                block.connections.push(self.connect()?);
            } else if self.at_name("init") {
                if block.init.is_some() {
                    return Err(Diagnostic::new(
                        "E0002",
                        self.token().span,
                        "a block declares init once",
                    ));
                }
                block.init = Some(self.named_body("init")?);
            } else if self.at_name("step") {
                if block.step.is_some() {
                    return Err(Diagnostic::new(
                        "E0002",
                        self.token().span,
                        "a block declares step once",
                    ));
                }
                block.step = Some(self.named_body("step")?);
            } else if self.at_name("state") || self.at_name("initial") || self.at_name("terminal") {
                block.states.push(self.state_decl()?);
            } else if self.at_name("from") {
                block.any_transitions.push(self.any_transitions()?);
            } else if self.at_name("types") {
                return Err(Diagnostic::new(
                    "E0002",
                    self.token().span,
                    "a block has no `types` map: make the type a generic parameter, `block def Name<Signal: Real = F64> { ... }`, and bind it where the block is used",
                ));
            } else {
                return Err(self.expected(
                    "a block member (param, calibration, input, output, var, block, connect, init, step, state, or from any)",
                ));
            }
            self.lines();
        }
        let end = self.take().span;
        self.line_end()?;
        block.span.end = end.end;
        Ok(block)
    }

    fn test_decl(&mut self) -> Parsed<Test> {
        let start = self.take().span;
        let name = self.string_literal()?;
        self.expect(Kind::LeftBrace, "'{' after the test name")?;
        let mut items = Vec::new();
        self.lines();
        while !self.at(Kind::RightBrace) {
            items.push(self.test_item()?);
            self.lines();
        }
        let end = self.take().span;
        self.line_end()?;
        Ok(Test {
            name,
            span: Span {
                start: start.start,
                end: end.end,
            },
            items,
        })
    }

    fn test_item(&mut self) -> Parsed<TestItem> {
        if self.at(Kind::Block) {
            return self.instance().map(TestItem::Instance);
        }
        if self.at(Kind::Connect) {
            return self.connect().map(TestItem::Connect);
        }
        if self.at_name("run") && !self.assignment_follows() {
            return self.run_item();
        }
        if self.at(Kind::Assert) {
            return self.assertion().map(TestItem::Assert);
        }
        self.statement().map(TestItem::Statement)
    }

    fn run_item(&mut self) -> Parsed<TestItem> {
        let start = self.take().span;
        let every = self.name()?;
        if every.text != "every" {
            return Err(Diagnostic::new(
                "E0002",
                every.span,
                "expected `every` and a duration, such as `run every 50 ms for 20 s`",
            ));
        }
        let period = self.expr(0)?;
        if !self.eat(Kind::For) {
            return Err(self.expected("`for` and a duration, such as `run every 50 ms for 20 s`"));
        }
        let duration = self.expr(0)?;
        let end = duration.span.end;
        self.line_end()?;
        Ok(TestItem::Run {
            period,
            duration,
            span: Span {
                start: start.start,
                end,
            },
        })
    }

    fn assertion(&mut self) -> Parsed<Assertion> {
        let start = self.take().span;
        let form = if self.at_name("always") && self.next_is(Kind::Colon) {
            self.take();
            self.expect(Kind::Colon, "':' after `always`")?;
            AssertForm::Always
        } else if self.at_name("never") && self.next_is(Kind::Colon) {
            self.take();
            self.expect(Kind::Colon, "':' after `never`")?;
            AssertForm::Never
        } else if self.at_name("eventually") && self.starts_a_form() {
            self.take();
            let by = self.name()?;
            if by.text != "by" {
                return Err(Diagnostic::new(
                    "E0002",
                    by.span,
                    "expected `by` and a time, such as `eventually by 60 s`",
                ));
            }
            let time = self.expr(0)?;
            self.expect(Kind::Colon, "':' after the `eventually` time")?;
            AssertForm::Eventually { by: time }
        } else if self.at_name("after") && self.starts_a_form() {
            self.take();
            let time = self.expr(0)?;
            let always = self.name()?;
            if always.text != "always" {
                return Err(Diagnostic::new(
                    "E0002",
                    always.span,
                    "expected `always` after the `after` time",
                ));
            }
            self.expect(Kind::Colon, "':' after `always`")?;
            AssertForm::AfterAlways { after: time }
        } else if self.at_name("at") {
            self.take();
            let time = self.expr(0)?;
            self.expect(Kind::Colon, "':' after the `at` time")?;
            AssertForm::At { time }
        } else {
            AssertForm::Once
        };
        let predicate = self.expr(0)?;
        self.line_end()?;
        let text = self.source_text(start.start, predicate.span.end);
        Ok(Assertion {
            form,
            span: Span {
                start: start.start,
                end: predicate.span.end,
            },
            predicate,
            text,
        })
    }

    /// The source between two spans, as one line with single spaces.
    fn source_text(&self, start: usize, end: usize) -> String {
        self.source
            .get(start.saturating_sub(self.offset)..end.saturating_sub(self.offset))
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn string_literal(&mut self) -> Parsed<String> {
        let token = self.expect(Kind::String(""), "a string")?;
        let Kind::String(raw) = token.kind else {
            unreachable!()
        };
        Ok(raw.to_owned())
    }

    fn at_name(&self, text: &str) -> bool {
        matches!(self.token().kind, Kind::Name(name) if name == text)
    }

    /// Whether the token after the current one is `kind`.
    fn next_is(&self, kind: Kind) -> bool {
        self.tokens.get(self.cursor + 1).is_some_and(|token| {
            std::mem::discriminant(&token.kind) == std::mem::discriminant(&kind)
        })
    }

    /// Whether the current name is being assigned to, so it is a local and not a keyword.
    fn assignment_follows(&self) -> bool {
        self.next_is(Kind::Assign)
            || self.next_is(Kind::Comma)
            || self.next_is(Kind::OpAssign(Binary::Add))
    }

    /// Whether what follows a contextual word starts an expression (a time or a name), as in
    /// `eventually by 60 s` or `after 3 s always`; otherwise the word is an ordinary name, as in
    /// `assert after == 2.0`.
    fn starts_a_form(&self) -> bool {
        matches!(
            self.tokens.get(self.cursor + 1).map(|token| token.kind),
            Some(Kind::Number(_) | Kind::Name(_) | Kind::Open)
        )
    }

    fn named_body(&mut self, keyword: &str) -> Parsed<Vec<Stmt>> {
        let name = self.name()?;
        if name.text != keyword {
            return Err(self.expected(keyword));
        }
        self.expect(Kind::LeftBrace, &format!("'{{' to open {keyword}"))?;
        let body = self.block();
        self.expect(Kind::RightBrace, &format!("'}}' to close {keyword}"))?;
        self.line_end()?;
        Ok(body)
    }

    fn port(&mut self, allow_default: bool) -> Parsed<Port> {
        self.take();
        let name = self.name()?;
        self.expect(Kind::Colon, "':' and a type")?;
        let ty = self.ty()?;
        let unit = self.unit_ann()?;
        let range = if self.at(Kind::In) {
            self.take();
            let low = self.expr(0)?;
            self.expect(Kind::Dot, "'.'")?;
            self.expect(Kind::Dot, "'..' in a port range, such as `in 0.0..1.0`")?;
            let high = self.expr(0)?;
            Some((low, high))
        } else {
            None
        };
        let default = if allow_default && self.eat(Kind::Assign) {
            Some(self.expr(0)?)
        } else {
            None
        };
        self.line_end()?;
        Ok(Port {
            name,
            ty,
            unit,
            range,
            default,
        })
    }

    fn calibration(&mut self) -> Parsed<Port> {
        let port = self.port(true)?;
        if port.default.is_none() {
            return Err(Diagnostic::new(
                "E0002",
                port.name.span,
                "a calibration needs a default, such as `calibration kp: F64 = 1.0`",
            ));
        }
        Ok(port)
    }

    fn instance(&mut self) -> Parsed<Instance> {
        let start = self.take().span;
        let name = self.name()?;
        if self.at(Kind::Assign) {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "a block usage is `block name: Definition<Types>(parameters)`, with a colon",
            ));
        }
        self.expect(
            Kind::Colon,
            "':' and the block definition after the usage name",
        )?;
        let (ty, type_args, arguments) = self.usage_tail()?;
        if self.at_name("every") {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "usages at other rates come with multi-rate entry points",
            ));
        }
        self.line_end()?;
        Ok(Instance {
            span: Span {
                start: start.start,
                end: self.tokens[self.cursor.saturating_sub(1)].span.end,
            },
            name,
            ty,
            type_args,
            arguments,
        })
    }

    fn type_params(&mut self) -> Parsed<Vec<TypeParam>> {
        if !self.eat_op(Binary::Lt) {
            return Ok(Vec::new());
        }
        let mut params = Vec::new();
        loop {
            let name = self.name()?;
            let bound = if self.eat(Kind::Colon) {
                self.name()?
            } else {
                Name {
                    text: String::new(),
                    span: name.span,
                }
            };
            let default = if self.eat(Kind::Assign) {
                Some(self.ty()?)
            } else {
                None
            };
            params.push(TypeParam {
                name,
                bound,
                default,
            });
            if self.eat_op(Binary::Gt) {
                break;
            }
            self.expect(Kind::Comma, "',' or '>' after a type parameter")?;
        }
        if params.is_empty() {
            return Err(self.expected("a type parameter"));
        }
        Ok(params)
    }

    fn type_args(&mut self) -> Parsed<Vec<TypeRef>> {
        if !self.eat_op(Binary::Lt) {
            return Ok(Vec::new());
        }
        let mut args = Vec::new();
        loop {
            args.push(self.ty()?);
            if self.eat_op(Binary::Gt) {
                break;
            }
            self.expect(Kind::Comma, "',' or '>' after a type argument")?;
        }
        if args.is_empty() {
            return Err(self.expected("a type argument"));
        }
        Ok(args)
    }

    fn connect(&mut self) -> Parsed<Connect> {
        let start = self.take().span;
        let source = self.qualified_name()?;
        if self.at(Kind::Arrow) {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "a connection is `connect <source> to <destination>`",
            ));
        }
        // `to` is a word only here; it stays an ordinary name everywhere else.
        if !self.at_name("to") {
            return Err(self.expected("'to' between connected ports"));
        }
        self.take();
        let destination = self.qualified_name()?;
        self.line_end()?;
        Ok(Connect {
            span: Span {
                start: start.start,
                end: destination.span.end,
            },
            source,
            destination,
        })
    }

    fn state_decl(&mut self) -> Parsed<State> {
        let start = self.token().span;
        let mut initial = false;
        let mut terminal = false;
        if self.at_name("initial") {
            self.take();
            initial = true;
            if self.at_name("terminal") {
                self.take();
                terminal = true;
            }
        } else if self.at_name("terminal") {
            self.take();
            terminal = true;
            if self.at_name("initial") {
                self.take();
                initial = true;
            }
        }
        if !self.at_name("state") {
            return Err(self.expected("`state` after `initial` or `terminal`"));
        }
        self.take();
        let name = self.name()?;
        self.expect(Kind::LeftBrace, "'{' after the state name")?;
        let mut state = State {
            name,
            initial,
            terminal,
            entry: None,
            during: None,
            exit: None,
            transitions: Vec::new(),
            span: start,
        };
        self.lines();
        while !self.at(Kind::RightBrace) {
            if self.at_name("entry") {
                if state.entry.is_some() {
                    return Err(Diagnostic::new(
                        "E0002",
                        self.token().span,
                        "a state declares entry once",
                    ));
                }
                state.entry = Some(self.named_body("entry")?);
            } else if self.at_name("during") {
                if state.during.is_some() {
                    return Err(Diagnostic::new(
                        "E0002",
                        self.token().span,
                        "a state declares during once",
                    ));
                }
                state.during = Some(self.named_body("during")?);
            } else if self.at_name("exit") {
                if state.exit.is_some() {
                    return Err(Diagnostic::new(
                        "E0002",
                        self.token().span,
                        "a state declares exit once",
                    ));
                }
                state.exit = Some(self.named_body("exit")?);
            } else if self.at(Kind::If) {
                state.transitions.push(self.transition_chain()?);
            } else {
                return Err(Diagnostic::new(
                    "E0002",
                    self.token().span,
                    "a state allows entry, during, exit, or a transition; put statements in `during { }`",
                ));
            }
            self.lines();
        }
        let end = self.take().span;
        self.line_end()?;
        state.span.end = end.end;
        Ok(state)
    }

    fn any_transitions(&mut self) -> Parsed<TransitionChain> {
        let start = self.take().span;
        if !self.at_name("any") {
            return Err(self.expected("`any` after `from`"));
        }
        self.take();
        let mut chain = self.transition_chain()?;
        chain.span.start = start.start;
        Ok(chain)
    }

    fn transition_chain(&mut self) -> Parsed<TransitionChain> {
        let start = self.token().span;
        let mut arms = vec![self.transition()?];
        loop {
            self.lines();
            if !(self.at(Kind::Else)
                && matches!(
                    self.tokens.get(self.cursor + 1).map(|token| token.kind),
                    Some(Kind::If)
                ))
            {
                break;
            }
            self.take();
            arms.push(self.transition()?);
        }
        let end = arms.last().map(|arm| arm.span.end).unwrap_or(start.end);
        Ok(TransitionChain {
            arms,
            span: Span {
                start: start.start,
                end,
            },
        })
    }

    fn transition(&mut self) -> Parsed<Transition> {
        let start = self.expect(Kind::If, "'if' to start a transition")?.span;
        let guard = self.expr(0)?;
        if self.at(Kind::LeftBrace) {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "a transition is `if <guard> -> <State>`; put statements in `during { }`",
            ));
        }
        self.expect(Kind::Arrow, "'->' and a target state")?;
        let target = self.name()?;
        let action = if self.eat(Kind::LeftBrace) {
            let body = self.block();
            self.expect(Kind::RightBrace, "'}' to close the transition action")?;
            body
        } else {
            Vec::new()
        };
        if !self.at(Kind::Else) {
            self.line_end()?;
        }
        Ok(Transition {
            span: Span {
                start: start.start,
                end: target.span.end,
            },
            guard,
            target,
            action,
        })
    }

    fn unit_ann(&mut self) -> Parsed<Option<UnitAnn>> {
        if !self.at(Kind::LeftBracket) {
            return Ok(None);
        }
        if !matches!(
            self.tokens.get(self.cursor + 1).map(|token| token.kind),
            Some(Kind::Name(_))
        ) {
            return Ok(None);
        }
        let start = self.take().span;
        let mut text = String::new();
        loop {
            let name = self.name()?;
            text.push_str(&name.text);
            if self.eat(Kind::RightBracket) {
                return Ok(Some(UnitAnn {
                    text,
                    span: Span {
                        start: start.start,
                        end: self.tokens[self.cursor - 1].span.end,
                    },
                }));
            }
            if self.eat_op(Binary::Div) {
                text.push('/');
            } else if self.eat_op(Binary::Mul) {
                text.push('*');
            } else {
                return Err(self.expected("']', '/', or '*' in a unit"));
            }
        }
    }

    fn ty(&mut self) -> Parsed<TypeRef> {
        self.nested(|parser| {
            if !parser.eat(Kind::Open) {
                let name = parser.qualified_name()?;
                if name.text == "Fixed" && matches!(parser.token().kind, Kind::Op(Binary::Lt)) {
                    let start = name.span;
                    parser.eat_op(Binary::Lt);
                    let word = parser.name()?;
                    parser.expect(Kind::Comma, "',' before the fraction bit count")?;
                    let size = parser.expect(Kind::Number(""), "a fraction bit count")?;
                    let Kind::Number(text) = size.kind else {
                        unreachable!()
                    };
                    let frac = text.parse::<u32>().map_err(|_| {
                        Diagnostic::new("E0004", size.span, "expected a fraction bit count")
                    })?;
                    if !parser.eat_op(Binary::Gt) {
                        return Err(parser.expected("'>' after the fixed-point type"));
                    }
                    return Ok(TypeRef::Fixed {
                        word,
                        frac,
                        span: Span {
                            start: start.start,
                            end: parser.tokens[parser.cursor - 1].span.end,
                        },
                    });
                }
                if name.text == "List" && parser.eat_op(Binary::Lt) {
                    let item = parser.ty()?;
                    if !parser.eat_op(Binary::Gt) {
                        return Err(parser.expected("'>' after the list type"));
                    }
                    return Ok(TypeRef::List(Box::new(item)));
                }
                if name.text == "Mat" && matches!(parser.token().kind, Kind::Op(Binary::Lt)) {
                    parser.eat_op(Binary::Lt);
                    let item = parser.ty()?;
                    parser.expect(Kind::Comma, "',' before the matrix row count")?;
                    let rows = parser.positive_size("a positive matrix row count")?;
                    parser.expect(Kind::Comma, "',' before the matrix column count")?;
                    let cols = parser.positive_size("a positive matrix column count")?;
                    if !parser.eat_op(Binary::Gt) {
                        return Err(parser.expected("'>' after the matrix type"));
                    }
                    return Ok(TypeRef::Matrix(Box::new(item), rows, cols));
                }
                if name.text != "Vec" || !matches!(parser.token().kind, Kind::Op(Binary::Lt)) {
                    if matches!(parser.token().kind, Kind::Op(Binary::Lt)) {
                        let args = parser.type_args()?;
                        return Ok(TypeRef::Apply(name, args));
                    }
                    return Ok(TypeRef::Named(name));
                }
                parser.eat_op(Binary::Lt);
                let item = parser.ty()?;
                parser.expect(Kind::Comma, "',' before the vector length")?;
                let length = parser.positive_size("a positive fixed vector length")?;
                if !parser.eat_op(Binary::Gt) {
                    return Err(parser.expected("'>' after the vector type"));
                }
                return Ok(TypeRef::Vector(Box::new(item), length));
            }
            let items = parser.list(Kind::Close, "')'", Self::ty)?;
            Ok(TypeRef::Tuple(items))
        })
    }

    fn function(&mut self) -> Parsed<Function> {
        let exported = self.eat(Kind::Export);
        self.expect(Kind::Fn, "'fn'")?;
        if self.at(Kind::Test) {
            // Before tests were declarations, a file's test was `fn test() -> Bool`. Take the
            // word so that recovery does not start a test declaration from it.
            let word = self.take().span;
            return Err(Diagnostic::new(
                "E0013",
                word,
                "a test is declared as `test \"name\" { ... }`, not as a function; \
                 `test` is a keyword. Wire blocks and `assert` over a `run`, or put the checks \
                 in the body (see docs/language.md#tests-and-debugging)",
            ));
        }
        let name = self.name()?;
        let type_params = self.type_params()?;
        self.expect(Kind::Open, "'('")?;
        let parameters = self.list(Kind::Close, "')'", Self::typed_name)?;
        self.expect(Kind::Arrow, "'->' and a return type")?;
        let result = self.ty()?;
        self.expect(Kind::LeftBrace, "'{' to open the function body")?;
        let body = self.block();
        self.expect(Kind::RightBrace, "'}' to close the function")?;
        self.line_end()?;
        Ok(Function {
            name,
            exported,
            type_params,
            parameters,
            result,
            body,
        })
    }

    fn positive_size(&mut self, message: &str) -> Parsed<usize> {
        let size = self.expect(Kind::Number(""), message)?;
        let Kind::Number(text) = size.kind else {
            unreachable!()
        };
        text.parse::<usize>()
            .ok()
            .filter(|length| *length > 0)
            .ok_or_else(|| Diagnostic::new("E0004", size.span, message))
    }

    fn list<T>(
        &mut self,
        close: Kind<'_>,
        description: &str,
        item: impl Fn(&mut Self) -> Parsed<T>,
    ) -> Parsed<Vec<T>> {
        let mut items = Vec::new();
        self.lines();
        while !self.eat(close) {
            items.push(self.with_matrix_entries(false, |parser| item(parser))?);
            self.lines();
            if self.eat(close) {
                break;
            }
            self.expect(Kind::Comma, &format!("',' or {description}"))?;
            self.lines();
        }
        Ok(items)
    }

    fn block_end(&self) -> bool {
        self.declaration_start() || self.at(Kind::RightBrace) || self.at(Kind::Eof)
    }

    /// Statements up to the closing brace, which the caller consumes.
    fn block(&mut self) -> Vec<Stmt> {
        let mut statements = Vec::new();
        self.lines();
        while !self.block_end() {
            match self.statement() {
                Ok(statement) => statements.push(statement),
                Err(error) => {
                    self.diagnostics.push(error);
                    while !self.at(Kind::Newline) && !self.block_end() {
                        self.take();
                    }
                    self.lines();
                }
            }
        }
        statements
    }

    fn statement(&mut self) -> Parsed<Stmt> {
        if matches!(self.token().kind, Kind::Name("while"))
            && !matches!(
                self.tokens.get(self.cursor + 1).map(|token| token.kind),
                Some(Kind::Assign | Kind::Comma | Kind::OpAssign(_))
            )
        {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "Cadlo has no `while`: every loop is bounded, so write `for i in 1:n { ... }`",
            ));
        }
        if self.eat(Kind::If) {
            return self.nested(Self::if_statement);
        }
        if self.eat(Kind::Match) {
            return self.nested(Self::match_statement);
        }
        if self.eat(Kind::For) {
            return self.nested(Self::for_statement);
        }
        let statement = if self.eat(Kind::Assert) {
            Stmt::Assert(self.expr(0)?)
        } else if self.eat(Kind::Return) {
            Stmt::Return(self.expr(0)?)
        } else if self.at(Kind::Name(""))
            && matches!(
                self.tokens.get(self.cursor + 1).map(|token| token.kind),
                Some(Kind::Assign | Kind::Comma | Kind::OpAssign(_))
            )
        {
            let mut names = vec![self.name()?];
            if let Kind::OpAssign(op) = self.token().kind {
                self.take();
                let value = self.expr(0)?;
                let target = names.remove(0);
                let span = Span {
                    start: target.span.start,
                    end: value.span.end,
                };
                let current = Expr {
                    kind: ExprKind::Name(target.clone()),
                    span: target.span,
                };
                self.line_end()?;
                return Ok(Stmt::Assign(
                    vec![target],
                    Expr {
                        kind: ExprKind::Binary(op, Box::new(current), Box::new(value)),
                        span,
                    },
                ));
            }
            while self.eat(Kind::Comma) {
                names.push(self.name()?);
            }
            self.expect(Kind::Assign, "'=' after the local names")?;
            Stmt::Assign(names, self.expr(0)?)
        } else {
            Stmt::Evaluate(self.expr(0)?)
        };
        self.line_end()?;
        Ok(statement)
    }

    fn for_statement(&mut self) -> Parsed<Stmt> {
        let index = self.name()?;
        self.expect(Kind::In, "'in' after the loop variable")?;
        let first = self.expr(0)?;
        self.expect(Kind::Colon, "':' in an inclusive range")?;
        let last = self.expr(0)?;
        self.expect(Kind::LeftBrace, "'{' to open the loop body")?;
        let body = self.block();
        self.expect(Kind::RightBrace, "'}' to close the for block")?;
        self.line_end()?;
        Ok(Stmt::For {
            index,
            first,
            last,
            body,
        })
    }

    fn if_statement(&mut self) -> Parsed<Stmt> {
        let mut branches = Vec::new();
        let mut otherwise = Vec::new();
        loop {
            let condition = self.expr(0)?;
            self.expect(Kind::LeftBrace, "'{' after the condition")?;
            branches.push((condition, self.block()));
            self.expect(Kind::RightBrace, "'}' to close the if block")?;
            if !self.eat(Kind::Else) {
                break;
            }
            if self.eat(Kind::If) {
                continue;
            }
            self.expect(Kind::LeftBrace, "'{' or 'if' after 'else'")?;
            otherwise = self.block();
            self.expect(Kind::RightBrace, "'}' to close the else block")?;
            break;
        }
        self.line_end()?;
        Ok(Stmt::If {
            branches,
            otherwise,
        })
    }

    fn match_statement(&mut self) -> Parsed<Stmt> {
        let value = self.expr(0)?;
        self.expect(Kind::LeftBrace, "'{' after the matched value")?;
        self.lines();
        let mut arms = Vec::new();
        while !self.at(Kind::RightBrace) {
            let mut ty = self.name()?;
            self.expect(Kind::Dot, "'.' in an enum variant")?;
            let mut variant = self.name()?;
            while self.eat(Kind::Dot) {
                ty.append(&variant);
                variant = self.name()?;
            }
            let bindings = if self.eat(Kind::Open) {
                self.list(Kind::Close, "')'", Self::name)?
            } else {
                Vec::new()
            };
            self.expect(Kind::FatArrow, "'=>' after the pattern")?;
            let body = if self.eat(Kind::LeftBrace) {
                let body = self.block();
                self.expect(Kind::RightBrace, "'}' to close the match arm")?;
                body
            } else {
                // A single statement on the arm's line, which ends the arm.
                let statement = self.nested(Self::statement)?;
                arms.push(MatchArm {
                    ty,
                    variant,
                    bindings,
                    body: vec![statement],
                });
                continue;
            };
            arms.push(MatchArm {
                ty,
                variant,
                bindings,
                body,
            });
            self.separator()?;
        }
        self.take();
        self.line_end()?;
        Ok(Stmt::Match { value, arms })
    }

    fn qualified_name(&mut self) -> Parsed<Name> {
        let mut name = self.name()?;
        while self.eat(Kind::Dot) {
            name.append(&self.name()?);
        }
        Ok(name)
    }

    fn duration_unit(&mut self) -> Option<&'static str> {
        let Kind::Name(name) = self.token().kind else {
            return None;
        };
        let unit = match name {
            "ns" => "ns",
            "us" => "us",
            "ms" => "ms",
            "s" => "s",
            _ => return None,
        };
        self.take();
        Some(unit)
    }

    /// Parses `parse` with the bracket-literal entry rule switched on or off.
    fn with_matrix_entries<T>(
        &mut self,
        on: bool,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<T> {
        let saved = std::mem::replace(&mut self.matrix_entries, on);
        let result = parse(self);
        self.matrix_entries = saved;
        result
    }

    /// Whether the `+` or `-` at the cursor starts a new entry of a bracket literal: a space
    /// before it and none after, as in MATLAB and Julia.
    fn starts_next_entry(&self) -> bool {
        if !self.matrix_entries || self.cursor == 0 {
            return false;
        }
        let operator = self.tokens[self.cursor].span;
        let before = self.tokens[self.cursor - 1].span.end < operator.start;
        let after = self.tokens.get(self.cursor + 1).is_some_and(|next| {
            next.span.start == operator.end && !matches!(next.kind, Kind::Newline)
        });
        before && after
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth == 128 {
            return Err(Diagnostic::new(
                "E0003",
                self.token().span,
                "syntax nesting limit exceeded",
            ));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn expr(&mut self, min_precedence: u8) -> Parsed<Expr> {
        self.nested(|parser| parser.expression(min_precedence))
    }

    fn expression(&mut self, min_precedence: u8) -> Parsed<Expr> {
        let mut left = self.prefix()?;
        loop {
            if self.at(Kind::Dot)
                && !matches!(
                    self.tokens.get(self.cursor + 1).map(|token| token.kind),
                    Some(Kind::Dot)
                )
            {
                self.take();
                let field = self.name()?;
                let span = Span {
                    start: left.span.start,
                    end: field.span.end,
                };
                left = Expr {
                    kind: ExprKind::Field(Box::new(left), field),
                    span,
                };
                if self.eat(Kind::Open) {
                    let name = left.path().ok_or_else(|| {
                        Diagnostic::new("E0002", span, "expected a qualified function name")
                    })?;
                    left = Expr {
                        kind: ExprKind::Call(name, self.list(Kind::Close, "')'", Self::argument)?),
                        span: Span {
                            start: span.start,
                            end: self.tokens[self.cursor - 1].span.end,
                        },
                    };
                }
                continue;
            }
            if self.eat(Kind::LeftBracket) {
                if matches!(
                    left.kind,
                    ExprKind::I64(_)
                        | ExprKind::F64(_)
                        | ExprKind::Duration(_)
                        | ExprKind::Unit(_, _)
                ) && matches!(self.token().kind, Kind::Name(_))
                {
                    self.cursor -= 1;
                    if let Some(unit) = self.unit_ann()? {
                        let span = Span {
                            start: left.span.start,
                            end: unit.span.end,
                        };
                        left = Expr {
                            kind: ExprKind::Unit(Box::new(left), unit),
                            span,
                        };
                        continue;
                    }
                }
                let index = self.with_matrix_entries(false, |parser| parser.expr(0))?;
                let close = self.expect(Kind::RightBracket, "']' after the index")?;
                let span = Span {
                    start: left.span.start,
                    end: close.span.end,
                };
                left = Expr {
                    kind: ExprKind::Index(Box::new(left), Box::new(index)),
                    span,
                };
                continue;
            }
            if self.at(Kind::Caret) {
                left = self.power(left)?;
                continue;
            }
            if matches!(self.token().kind, Kind::Op(Binary::Mul))
                && matches!(
                    self.tokens.get(self.cursor + 1),
                    Some(next) if matches!(next.kind, Kind::Op(Binary::Mul))
                        && next.span.start == self.token().span.end
                )
            {
                return Err(Diagnostic::new(
                    "E0002",
                    self.token().span,
                    "Cadlo writes powers as `x ^ 2`, with a constant integer exponent",
                ));
            }
            if self.at(Kind::Approx) {
                if 3 < min_precedence {
                    break;
                }
                self.take();
                self.lines();
                let right = self.expr(4)?;
                let within = self.name()?;
                if within.text != "within" {
                    return Err(Diagnostic::new(
                        "E0002",
                        within.span,
                        "expected `within` and a tolerance after `~=`",
                    ));
                }
                let tolerance = self.expr(4)?;
                let span = Span {
                    start: left.span.start,
                    end: tolerance.span.end,
                };
                left = Expr {
                    kind: ExprKind::Approx {
                        left: Box::new(left),
                        right: Box::new(right),
                        tolerance: Box::new(tolerance),
                    },
                    span,
                };
                continue;
            }
            let op = match self.token().kind {
                Kind::Op(op) => op,
                Kind::Name("or") => Binary::Or,
                Kind::Name("and") => Binary::And,
                _ => break,
            };
            if matches!(op, Binary::Add | Binary::Sub) && self.starts_next_entry() {
                break;
            }
            let precedence = match op {
                Binary::Or => 1,
                Binary::And => 2,
                Binary::Eq | Binary::Ne => 3,
                Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge => 4,
                Binary::Add | Binary::Sub => 5,
                Binary::Mul | Binary::Div | Binary::ElMul | Binary::ElDiv => 6,
            };
            if precedence < min_precedence {
                break;
            }
            self.take();
            self.lines();
            let right = self.expr(precedence + 1)?;
            let span = Span {
                start: left.span.start,
                end: right.span.end,
            };
            left = Expr {
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                span,
            };
        }
        Ok(left)
    }

    /// `base ^ n` with an integer literal `n` from 1 to `MAX_POWER` is `base * base * ...`, so
    /// units, fixed-point widths and both backends follow the existing `*` rules and nothing
    /// calls a math library.
    fn power(&mut self, base: Expr) -> Parsed<Expr> {
        const MAX_POWER: u32 = 16;
        self.take();
        let token = self.token();
        let exponent = match token.kind {
            Kind::Number(text) if text.bytes().all(|byte| byte.is_ascii_digit()) => {
                text.parse::<u32>().ok()
            }
            _ => None,
        };
        let Some(exponent) = exponent.filter(|n| (1..=MAX_POWER).contains(n)) else {
            return Err(Diagnostic::new(
                "E0002",
                token.span,
                format!("the exponent of `^` is an integer literal from 1 to {MAX_POWER}"),
            ));
        };
        self.take();
        if self.at(Kind::Caret) {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "`^` does not chain; write the parentheses, such as `(x ^ 2) ^ 2`",
            ));
        }
        let end = self.tokens[self.cursor - 1].span.end;
        let span = Span {
            start: base.span.start,
            end,
        };
        let mut product = base.clone();
        for _ in 1..exponent {
            product = Expr {
                kind: ExprKind::Binary(Binary::Mul, Box::new(product), Box::new(base.clone())),
                span,
            };
        }
        product.span = span;
        Ok(product)
    }

    fn if_expression(&mut self) -> Parsed<Expr> {
        let start = self.take().span.start;
        let condition = self.expr(0)?;
        self.expect(Kind::LeftBrace, "'{' after the condition")?;
        self.lines();
        let then = self.expr(0)?;
        self.lines();
        self.expect(Kind::RightBrace, "'}' to close the value")?;
        if !self.eat(Kind::Else) {
            return Err(Diagnostic::new(
                "E0002",
                self.token().span,
                "an `if` expression needs an `else { ... }` value",
            ));
        }
        let otherwise = if self.at(Kind::If) {
            self.if_expression()?
        } else {
            self.expect(Kind::LeftBrace, "'{' or 'if' after 'else'")?;
            self.lines();
            let value = self.expr(0)?;
            self.lines();
            self.expect(Kind::RightBrace, "'}' to close the value")?;
            value
        };
        let end = self.tokens[self.cursor - 1].span.end;
        Ok(Expr {
            kind: ExprKind::If(Box::new(condition), Box::new(then), Box::new(otherwise)),
            span: Span { start, end },
        })
    }

    fn prefix(&mut self) -> Parsed<Expr> {
        if self.at(Kind::If) {
            return self.if_expression();
        }
        let token = self.token();
        let kind = match token.kind {
            Kind::String(raw) => {
                self.take();
                let mut text = String::new();
                let mut chars = raw.chars();
                while let Some(ch) = chars.next() {
                    if ch != '\\' {
                        text.push(ch);
                        continue;
                    }
                    text.push(match chars.next() {
                        Some('n') => '\n',
                        Some('r') => '\r',
                        Some('t') => '\t',
                        Some('\\') => '\\',
                        Some('"') => '"',
                        _ => {
                            return Err(Diagnostic::new(
                                "E0004",
                                token.span,
                                "invalid string escape",
                            ))
                        }
                    });
                }
                ExprKind::String(text)
            }
            Kind::Name(_) => {
                let name = self.name()?;
                if name.text == "after" && matches!(self.token().kind, Kind::Number(_)) {
                    let duration = self.expr(7)?;
                    return Ok(Expr {
                        span: Span {
                            start: name.span.start,
                            end: duration.span.end,
                        },
                        kind: ExprKind::After(Box::new(duration)),
                    });
                }
                if name.text == "not" {
                    let inner = self.expr(7)?;
                    return Ok(Expr {
                        span: Span {
                            start: name.span.start,
                            end: inner.span.end,
                        },
                        kind: ExprKind::Unary(Unary::Not, Box::new(inner)),
                    });
                }
                if name.text == "Fixed" && matches!(self.token().kind, Kind::Op(Binary::Lt)) {
                    self.cursor -= 1;
                    let ty = self.ty()?;
                    self.expect(Kind::Open, "'(' after the fixed-point conversion")?;
                    let arguments = self.list(Kind::Close, "')'", Self::argument)?;
                    let [(None, value)] = arguments.as_slice() else {
                        return Err(Diagnostic::new(
                            "E0002",
                            name.span,
                            "fixed-point conversion takes one argument",
                        ));
                    };
                    return Ok(Expr {
                        span: Span {
                            start: name.span.start,
                            end: self.tokens[self.cursor - 1].span.end,
                        },
                        kind: ExprKind::Convert(ty, Box::new(value.clone())),
                    });
                }
                if self.eat(Kind::Open) {
                    ExprKind::Call(name, self.list(Kind::Close, "')'", Self::argument)?)
                } else {
                    ExprKind::Name(name)
                }
            }
            Kind::True | Kind::False => {
                self.take();
                ExprKind::Bool(matches!(token.kind, Kind::True))
            }
            Kind::Number(text) if !text.contains(['.', 'e', 'E']) => {
                self.take();
                let value = text.parse::<i64>().map_err(|_| {
                    Diagnostic::new("E0004", token.span, "I64 literal out of range")
                })?;
                if let Some(unit) = self.duration_unit() {
                    ExprKind::Duration(duration_ns(value as f64, unit, token.span)?)
                } else {
                    ExprKind::I64(value)
                }
            }
            Kind::Number(text) => {
                self.take();
                if let Some(unit) = self.duration_unit() {
                    let value = text.parse::<f64>().map_err(|_| {
                        Diagnostic::new("E0004", token.span, "duration literal out of range")
                    })?;
                    ExprKind::Duration(duration_ns(value, unit, token.span)?)
                } else {
                    let value = text
                        .parse::<f64>()
                        .ok()
                        .filter(|number| number.is_finite())
                        .ok_or_else(|| {
                            Diagnostic::new("E0004", token.span, "invalid finite F64 literal")
                        })?;
                    ExprKind::F64(value)
                }
            }
            Kind::Not | Kind::Op(Binary::Sub) => {
                self.take();
                let op = if matches!(token.kind, Kind::Not) {
                    Unary::Not
                } else {
                    Unary::Neg
                };
                if matches!(op, Unary::Neg)
                    && matches!(self.token().kind, Kind::Number("9223372036854775808"))
                {
                    self.take();
                    ExprKind::I64(i64::MIN)
                } else {
                    ExprKind::Unary(op, Box::new(self.expr(7)?))
                }
            }
            Kind::Open => {
                self.take();
                self.lines();
                if self.eat(Kind::Close) {
                    ExprKind::Tuple(Vec::new())
                } else {
                    let first = self.with_matrix_entries(false, |parser| parser.expr(0))?;
                    self.lines();
                    if let Ok(close) = self.expect(Kind::Close, "')'") {
                        return Ok(Expr {
                            span: Span {
                                start: token.span.start,
                                end: close.span.end,
                            },
                            ..first
                        });
                    }
                    self.expect(Kind::Comma, "',' or ')'")?;
                    let mut items = vec![first];
                    items.extend(self.list(Kind::Close, "')'", |parser| parser.expr(0))?);
                    ExprKind::Tuple(items)
                }
            }
            Kind::LeftBracket => {
                self.take();
                self.bracket_literal()?
            }
            _ => return Err(self.expected("an expression")),
        };
        Ok(Expr {
            kind,
            span: Span {
                start: token.span.start,
                end: self.tokens[self.cursor - 1].span.end,
            },
        })
    }

    /// `[a, b, c]` is a vector. A matrix separates rows with `;` or a line break and entries
    /// with commas or spaces: `[1.0 -0.1; 0.0 1.0]`, `[1.0, -0.1; 0.0, 1.0]`. A line break right
    /// after a comma continues the row. `+` or `-` with a space before and none after starts a
    /// new entry, so `[a -b]` has two entries and `[a - b]` one.
    fn bracket_literal(&mut self) -> Parsed<ExprKind> {
        self.lines();
        if self.eat(Kind::RightBracket) {
            return Ok(ExprKind::Vector(Vec::new()));
        }
        self.with_matrix_entries(true, Self::bracket_entries)
    }

    fn bracket_entries(&mut self) -> Parsed<ExprKind> {
        let mut rows = vec![vec![self.expr(0)?]];
        let mut commas = false;
        loop {
            let broke_row = self.skip_matrix_newlines();
            if self.eat(Kind::RightBracket) {
                break;
            }
            if self.eat(Kind::Semicolon) {
                self.skip_matrix_newlines();
                if self.eat(Kind::RightBracket) {
                    break;
                }
                rows.push(vec![self.expr(0)?]);
                continue;
            }
            if self.eat(Kind::Comma) {
                commas = true;
                self.skip_matrix_newlines();
                if self.eat(Kind::RightBracket) {
                    break;
                }
            } else if broke_row {
                rows.push(Vec::new());
            }
            let entry = self.expr(0)?;
            rows.last_mut().unwrap().push(entry);
        }
        if rows.len() == 1 && (commas || rows[0].len() == 1) {
            Ok(ExprKind::Vector(rows.pop().unwrap()))
        } else {
            Ok(ExprKind::Matrix(rows))
        }
    }

    fn skip_matrix_newlines(&mut self) -> bool {
        let start = self.cursor;
        self.lines();
        self.cursor > start
    }

    fn argument(&mut self) -> Parsed<(Option<Name>, Expr)> {
        let label = if self.at(Kind::Name(""))
            && matches!(
                self.tokens.get(self.cursor + 1).map(|token| token.kind),
                Some(Kind::Assign)
            ) {
            let label = self.name()?;
            self.take();
            Some(label)
        } else {
            None
        };
        Ok((label, self.expr(0)?))
    }
}

fn duration_ns(count: f64, unit: &str, span: Span) -> Parsed<i64> {
    let scale = match unit {
        "ns" => 1.0,
        "us" => 1_000.0,
        "ms" => 1_000_000.0,
        "s" => 1_000_000_000.0,
        _ => unreachable!("checked duration unit"),
    };
    let nanos = count * scale;
    if !nanos.is_finite()
        || nanos.fract() != 0.0
        || nanos < i64::MIN as f64
        || nanos > i64::MAX as f64
    {
        return Err(Diagnostic::new(
            "E0004",
            span,
            "a duration literal must land on a whole number of nanoseconds",
        ));
    }
    Ok(nanos as i64)
}

impl TypeRef {
    /// The type as it is written in a source.
    pub fn text(&self) -> String {
        match self {
            TypeRef::Named(name) => name.text.clone(),
            TypeRef::Apply(name, args) => format!(
                "{}<{}>",
                name.text,
                args.iter()
                    .map(TypeRef::text)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            TypeRef::Tuple(items) => format!(
                "({})",
                items
                    .iter()
                    .map(TypeRef::text)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            TypeRef::Vector(item, length) => format!("Vec<{}, {length}>", item.text()),
            TypeRef::Matrix(item, rows, cols) => format!("Mat<{}, {rows}, {cols}>", item.text()),
            TypeRef::List(item) => format!("List<{}>", item.text()),
            TypeRef::Fixed { word, frac, .. } => format!("Fixed<{}, {frac}>", word.text),
        }
    }
}
