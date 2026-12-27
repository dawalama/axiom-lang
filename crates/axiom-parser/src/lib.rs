//! Strict, canonical-form parser for Axiom (`.ax`).
//!
//! Local binding annotations are optional. Function signatures and returns
//! are explicit. Control-flow headers are parenthesized.

use axiom_ast::{
    BinOp, Block, Diagnostic, EnumDecl, Expr, ExprKind, Field, FieldInit, FnDecl, ImportDecl, Item,
    MatchArm, NodeId, Param, Pattern, Program, Span, Stmt, StmtKind, StructDecl, TypeAliasDecl,
    TypeExpr, TypeKind, UnOp, Variant,
};

// ---------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(u64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    Kw(&'static str),
    Punct(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

pub const KEYWORDS: &[&str] = &[
    "fn",
    "import",
    "struct",
    "enum",
    "type",
    "where",
    "self",
    "region",
    "requires",
    "ensures",
    "if",
    "else",
    "while",
    "invariant",
    "decreases",
    "for",
    "in",
    "match",
    "return",
    "true",
    "false",
    "and",
    "or",
    "not",
    "let",
    "pub",
    "break",
    "continue",
];

const PUNCT: &[&str] = &[
    "->", "::", "=>", "==", "!=", "<=", ">=", "++", "(", ")", "{", "}", "[", "]", ",", ";", ":",
    ".", "=", "<", ">", "+", "-", "*", "/", "%", "@", "?",
];

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

pub fn lex(source: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    lex_with_repairs(source, None)
}

fn lex_with_repairs(
    source: &str,
    mut edits: Option<&mut Vec<(Span, String)>>,
) -> (Vec<Token>, Vec<Diagnostic>) {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut diagnostics = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;

    macro_rules! diag {
        ($id:expr, $msg:expr, $start:expr, $end:expr, $line:expr, $col:expr) => {
            diagnostics.push(
                Diagnostic::error($id, "parse_error", $msg)
                    .at(0, Span::new($start, $end, $line, $col)),
            )
        };
    }

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' => {
                i += 1;
                col += 1;
            }
            b'\n' => {
                i += 1;
                line += 1;
                col = 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => {
                let (value, end, ok) = lex_string(bytes, i + 1, false);
                let span = Span::new(i, end, line, col);
                if !ok {
                    diag!(
                        "AX-PARSE-002",
                        "unterminated or invalid string literal",
                        i,
                        end,
                        line,
                        col
                    );
                }
                tokens.push(Token {
                    tok: Tok::Str(value),
                    span,
                });
                advance_pos(bytes, i, end, &mut line, &mut col);
                i = end;
            }
            b'b' if bytes.get(i + 1) == Some(&b'"') => {
                let (value, end, ok) = lex_string(bytes, i + 2, true);
                let span = Span::new(i, end, line, col);
                if !ok {
                    diag!(
                        "AX-PARSE-002",
                        "unterminated or invalid bytes literal",
                        i,
                        end,
                        line,
                        col
                    );
                }
                tokens.push(Token {
                    tok: Tok::Bytes(value.into_bytes()),
                    span,
                });
                advance_pos(bytes, i, end, &mut line, &mut col);
                i = end;
            }
            b'0'..=b'9' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let mut is_float = false;
                if bytes.get(i) == Some(&b'.')
                    && bytes.get(i + 1).is_some_and(|c| c.is_ascii_digit())
                {
                    is_float = true;
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let text = std::str::from_utf8(&bytes[start..i]).unwrap_or("0");
                let span = Span::new(start, i, line, col);
                if is_float {
                    match text.parse::<f64>() {
                        Ok(v) => tokens.push(Token {
                            tok: Tok::Float(v),
                            span,
                        }),
                        Err(_) => {
                            diag!("AX-PARSE-004", "invalid float literal", start, i, line, col);
                            tokens.push(Token {
                                tok: Tok::Float(0.0),
                                span,
                            });
                        }
                    }
                } else {
                    match text.parse::<u64>() {
                        Ok(v) => tokens.push(Token {
                            tok: Tok::Int(v),
                            span,
                        }),
                        Err(_) => {
                            diag!(
                                "AX-PARSE-004",
                                "integer literal does not fit in U64",
                                start,
                                i,
                                line,
                                col
                            );
                            tokens.push(Token {
                                tok: Tok::Int(0),
                                span,
                            });
                        }
                    }
                }
                col += i - start;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let text = std::str::from_utf8(&bytes[start..i]).unwrap_or("");
                let span = Span::new(start, i, line, col);
                let tok = match KEYWORDS.iter().find(|k| **k == text) {
                    Some(kw) => Tok::Kw(kw),
                    None => Tok::Ident(text.to_string()),
                };
                tokens.push(Token { tok, span });
                col += i - start;
            }
            _ => {
                let rest = &source[i..];
                // Only fix tokens at lexer boundaries. Quoted data, comments
                // and the ordinary != operator must remain byte-for-byte intact.
                if let Some(changes) = edits.as_mut() {
                    if rest.starts_with("==>") {
                        tokens.push(Token {
                            tok: Tok::Punct("==>"),
                            span: Span::new(i, i + 3, line, col),
                        });
                        i += 3;
                        col += 3;
                        continue;
                    }
                    let replacement = if rest.starts_with("&&") {
                        Some((2, "and"))
                    } else if rest.starts_with("||") {
                        Some((2, "or"))
                    } else if b == b'!' && !rest.starts_with("!=") {
                        Some((1, "not"))
                    } else {
                        None
                    };
                    if let Some((width, word)) = replacement {
                        let span = Span::new(i, i + width, line, col);
                        changes.push((span, format!(" {word} ")));
                        tokens.push(Token {
                            tok: Tok::Kw(word),
                            span,
                        });
                        i += width;
                        col += width;
                        continue;
                    }
                }
                match PUNCT.iter().find(|p| rest.starts_with(**p)) {
                    Some(p) => {
                        tokens.push(Token {
                            tok: Tok::Punct(p),
                            span: Span::new(i, i + p.len(), line, col),
                        });
                        i += p.len();
                        col += p.len();
                    }
                    None => {
                        let ch = rest.chars().next().unwrap_or('?');
                        let hint = if ch == '?' {
                            " (Axiom has no ternary operator; use if/else)"
                        } else if ch == '&' {
                            " (use `and` instead of `&&`)"
                        } else if ch == '|' {
                            " (use `or` instead of `||`)"
                        } else {
                            ""
                        };
                        diag!(
                            "AX-PARSE-003",
                            format!("character '{ch}' is not valid Axiom syntax{hint}"),
                            i,
                            i + ch.len_utf8(),
                            line,
                            col
                        );
                        i += ch.len_utf8();
                        col += 1;
                    }
                }
            }
        }
    }

    tokens.push(Token {
        tok: Tok::Eof,
        span: Span::new(bytes.len(), bytes.len(), line, col),
    });
    (tokens, diagnostics)
}

fn advance_pos(bytes: &[u8], start: usize, end: usize, line: &mut usize, col: &mut usize) {
    for b in &bytes[start..end] {
        if *b == b'\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
    }
}

fn lex_string(bytes: &[u8], mut i: usize, _is_bytes: bool) -> (String, usize, bool) {
    let mut out: Vec<u8> = Vec::new();
    let mut ok = true;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return (String::from_utf8_lossy(&out).into_owned(), i + 1, ok),
            b'\\' => {
                i += 1;
                match bytes.get(i) {
                    Some(b'n') => out.push(b'\n'),
                    Some(b't') => out.push(b'\t'),
                    Some(b'r') => out.push(b'\r'),
                    Some(b'"') => out.push(b'"'),
                    Some(b'\\') => out.push(b'\\'),
                    Some(b'0') => out.push(0),
                    Some(b'x') => {
                        let hi = bytes.get(i + 1).and_then(hex_val);
                        let lo = bytes.get(i + 2).and_then(hex_val);
                        match (hi, lo) {
                            (Some(h), Some(l)) => {
                                out.push(h * 16 + l);
                                i += 2;
                            }
                            _ => ok = false,
                        }
                    }
                    _ => ok = false,
                }
                i += 1;
            }
            b'\n' => {
                ok = false;
                return (String::from_utf8_lossy(&out).into_owned(), i, ok);
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    (String::from_utf8_lossy(&out).into_owned(), i, false)
}

fn hex_val(b: &u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct ParseOutput {
    pub next_id: NodeId,
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse(source: &str) -> ParseOutput {
    parse_with_file(source, None)
}

pub fn parse_with_file(source: &str, file: Option<&str>) -> ParseOutput {
    parse_with_offset(source, file, 1)
}

pub fn parse_with_offset(source: &str, file: Option<&str>, start_id: NodeId) -> ParseOutput {
    let (tokens, lex_diags) = lex(source);
    let mut parser = Parser::new(tokens, file.map(str::to_string));
    parser.next_id = start_id;
    let program = parser.parse_program();
    let mut diagnostics = lex_diags;
    diagnostics.extend(parser.diagnostics);
    ParseOutput {
        next_id: parser.next_id,
        program,
        diagnostics,
    }
}

/// Only `axiomc fix` requests recovery. Never expose the temporary AST to checking.
/// The resulting source must pass the ordinary parser before any edit is returned.
pub fn fix_syntax(source: &str) -> Result<(String, Vec<String>), Vec<Diagnostic>> {
    let mut edits = Vec::new();
    let (tokens, diagnostics) = lex_with_repairs(source, Some(&mut edits));
    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }
    let mut parser = Parser::new(tokens, None);
    parser.edits = Some(edits);
    let program = parser.parse_program();
    if !parser.diagnostics.is_empty() {
        return Err(parser.diagnostics);
    }
    let mut edits = parser.edits.unwrap();
    // A lowercase primitive spelling might be a user-defined type. A single
    // file cannot resolve imported declarations, so leave those names alone.
    if program.imports.is_empty() {
        for (span, canonical) in parser.type_edits {
            let original = &source[span.start as usize..span.end as usize];
            let declared = program.items.iter().any(|item| match item {
                Item::Struct(s) => s.name == original,
                Item::Enum(e) => e.name == original,
                Item::TypeAlias(t) => t.name == original,
                Item::Fn(_) => false,
            });
            if !declared {
                edits.push((span, canonical.into()));
            }
        }
    }
    // Insert the implication's opening parenthesis before repairing a leading !.
    edits.sort_by_key(|(span, _)| (span.start, span.end));
    let mut fixed = String::with_capacity(source.len());
    let mut descriptions = Vec::new();
    let mut cursor = 0;
    for (span, replacement) in edits {
        let (start, end) = (span.start as usize, span.end as usize);
        fixed.push_str(&source[cursor..start]);
        fixed.push_str(&replacement);
        descriptions.push(format!(
            "{}:{} replace `{}` with `{}`",
            span.line,
            span.column,
            &source[start..end],
            replacement
        ));
        cursor = end;
    }
    fixed.push_str(&source[cursor..]);
    if !descriptions.is_empty() {
        let output = parse(&fixed);
        if !output.diagnostics.is_empty() {
            return Err(output.diagnostics);
        }
    }
    Ok((fixed, descriptions))
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    next_id: NodeId,
    file: Option<String>,
    diagnostics: Vec<Diagnostic>,
    edits: Option<Vec<(Span, String)>>,
    type_edits: Vec<(Span, &'static str)>,
}

impl Parser {
    fn new(tokens: Vec<Token>, file: Option<String>) -> Self {
        Self {
            tokens,
            pos: 0,
            next_id: 1,
            file,
            diagnostics: Vec::new(),
            edits: None,
            type_edits: Vec::new(),
        }
    }

    fn next_id(&mut self) -> NodeId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_tok(&self) -> &Tok {
        &self.peek().tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.tokens[(self.pos + n).min(self.tokens.len() - 1)].tok
    }

    fn bump(&mut self) -> Token {
        let token = self.tokens[self.pos.min(self.tokens.len() - 1)].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        token
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek_tok(), Tok::Eof)
    }

    fn check_punct(&self, p: &str) -> bool {
        matches!(self.peek_tok(), Tok::Punct(q) if *q == p)
    }

    fn check_kw(&self, k: &str) -> bool {
        matches!(self.peek_tok(), Tok::Kw(q) if *q == k)
    }

    fn eat_punct(&mut self, p: &str) -> Option<Token> {
        if self.check_punct(p) {
            Some(self.bump())
        } else {
            None
        }
    }

    fn eat_kw(&mut self, k: &str) -> Option<Token> {
        if self.check_kw(k) {
            Some(self.bump())
        } else {
            None
        }
    }

    fn prev_kw(&self) -> Option<&str> {
        if self.pos == 0 {
            return None;
        }
        match &self.tokens[self.pos - 1].tok {
            Tok::Kw(name) => Some(name),
            _ => None,
        }
    }

    fn expect_punct(&mut self, p: &str) -> Option<Token> {
        if let Some(token) = self.eat_punct(p) {
            return Some(token);
        }
        let hint = match self.peek_tok() {
            Tok::Punct(">") if p == "]" => ". Close type arguments with `]`, as in `Map[Str, U64]`",
            Tok::Ident(op) if op == "implies" && p == ")" => {
                ". Write `not (A) or (B)` for `A implies B`"
            }
            Tok::Ident(_) | Tok::Kw(_) if p == "(" && self.prev_kw() == Some("match") => {
                ". Write `match (value) { ... }`"
            }
            Tok::Ident(_) | Tok::Kw(_) if p == "(" && self.prev_kw() == Some("if") => {
                ". Write `if (cond) { ... }`"
            }
            Tok::Ident(_) | Tok::Kw(_) if p == "(" && self.prev_kw() == Some("while") => {
                ". Write `while (cond) { ... }`"
            }
            _ => "",
        };
        self.error(
            "AX-PARSE-001",
            format!("expected '{p}', found {}{hint}", describe(self.peek_tok())),
            self.peek().span,
        );
        None
    }

    fn expect_ident(&mut self) -> Option<(String, Span)> {
        if let Tok::Ident(name) = self.peek_tok().clone() {
            let token = self.bump();
            Some((name, token.span))
        } else {
            self.error(
                "AX-PARSE-001",
                format!("expected identifier, found {}", describe(self.peek_tok())),
                self.peek().span,
            );
            None
        }
    }

    fn error(&mut self, id: &str, message: impl Into<String>, span: Span) {
        let mut diag = Diagnostic::error(id, "parse_error", message).at(0, span);
        diag.file = self.file.clone();
        self.diagnostics.push(diag);
    }

    fn node_span(&mut self, start: Span, end: Span) -> Span {
        start.merge(end)
    }

    // -- program ------------------------------------------------------------

    fn parse_program(&mut self) -> Program {
        let mut imports = Vec::new();
        let mut items = Vec::new();
        while !self.at_eof() {
            let before = self.pos;
            if self.eat_kw("import").is_some() {
                let start = self.tokens[self.pos.saturating_sub(1)].span;
                match self.peek_tok().clone() {
                    Tok::Str(path) => {
                        self.bump();
                        if let Some(semi) = self.expect_punct(";") {
                            let id = self.next_id();
                            imports.push(ImportDecl {
                                id,
                                span: start.merge(semi.span),
                                path,
                            });
                        }
                    }
                    other => {
                        self.error(
                            "AX-PARSE-001",
                            format!(
                                "expected string path after `import`, found {}",
                                describe(&other)
                            ),
                            self.peek().span,
                        );
                        self.recover_to_item();
                    }
                }
                if self.pos == before {
                    self.bump();
                }
                continue;
            }
            match self.parse_item() {
                Some(item) => items.push(item),
                None => self.recover_to_item(),
            }
            if self.pos == before {
                self.bump();
            }
        }
        Program { imports, items }
    }

    fn recover_to_item(&mut self) {
        let mut depth = 0i32;
        // Always make progress past the token that failed.
        if !self.at_eof() {
            self.bump();
        }
        while !self.at_eof() {
            match self.peek_tok() {
                Tok::Punct("{") => depth += 1,
                Tok::Punct("}") => depth -= 1,
                Tok::Kw("fn")
                | Tok::Kw("struct")
                | Tok::Kw("enum")
                | Tok::Kw("type")
                | Tok::Kw("pub")
                    if depth <= 0 =>
                {
                    return;
                }
                _ => {}
            }
            self.bump();
        }
    }

    fn parse_item(&mut self) -> Option<Item> {
        let mut boundary: Option<String> = None;
        let mut is_test = false;
        while self.check_punct("@") {
            let at = self.expect_punct("@")?;
            let (attr, attr_span) = self.expect_ident()?;
            if attr == "test" {
                is_test = true;
            } else if attr == "boundary" {
                self.expect_punct("(")?;
                let (_arg, _) = self.expect_ident()?;
                let _close = self.expect_punct(")")?;
                boundary = Some(attr);
            } else {
                let mut end = attr_span;
                if self.eat_punct("(").is_some() {
                    let _ = self.expect_ident();
                    if let Some(c) = self.expect_punct(")") {
                        end = c.span;
                    }
                }
                self.error(
                    "AX-PARSE-020",
                    format!("unknown attribute `@{attr}` (supported: `@boundary(json)`, `@test`)"),
                    at.span.merge(end),
                );
            }
        }
        let is_pub = self.eat_kw("pub").is_some();
        if self.eat_kw("fn").is_some() {
            if boundary.is_some() {
                self.error(
                    "AX-PARSE-001",
                    "attribute `@boundary` can only be applied to a `struct`",
                    self.peek().span,
                );
            }
            return self.parse_fn(is_pub, is_test).map(Item::Fn);
        }
        if self.eat_kw("struct").is_some() {
            if is_test {
                self.error(
                    "AX-PARSE-001",
                    "attribute `@test` can only be applied to a `fn`",
                    self.peek().span,
                );
            }
            return self.parse_struct(is_pub, boundary).map(Item::Struct);
        }
        if self.eat_kw("enum").is_some() {
            return self.parse_enum(is_pub).map(Item::Enum);
        }
        if self.eat_kw("type").is_some() {
            return self.parse_type_alias(is_pub).map(Item::TypeAlias);
        }
        self.error(
            "AX-PARSE-001",
            format!(
                "expected an item (`fn`, `struct`, `enum`, `type`), found {}",
                describe(self.peek_tok())
            ),
            self.peek().span,
        );
        None
    }

    fn parse_fn(&mut self, is_pub: bool, is_test: bool) -> Option<FnDecl> {
        let start = self.tokens[self.pos.saturating_sub(1)].span;
        let (name, _) = self.expect_ident()?;
        self.expect_punct("(")?;
        let mut params = Vec::new();
        if !self.check_punct(")") {
            loop {
                params.push(self.parse_param()?);
                if self.eat_punct(",").is_none() {
                    break;
                }
                if self.check_punct(")") {
                    break;
                }
            }
        }
        self.expect_punct(")")?;
        self.expect_punct("->")?;
        let ret = self.parse_type()?;
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        loop {
            if self.eat_kw("requires").is_some() {
                self.expect_punct("(")?;
                requires.push(self.parse_expr());
                self.expect_punct(")")?;
            } else if self.eat_kw("ensures").is_some() {
                self.expect_punct("(")?;
                ensures.push(self.parse_expr());
                self.expect_punct(")")?;
            } else {
                break;
            }
            self.repair_clause_terminator();
        }
        let body = if let Some(eq) = self.eat_punct("=") {
            if is_test
                || !matches!(&ret.kind, TypeKind::Name { name } if matches!(name.as_str(), "Bool" | "U8" | "U32" | "U64" | "I64"))
                || params
                    .iter()
                    .any(|p| !matches!(p, Param::Value { .. }) || p.name() == "result")
            {
                self.error(
                    "AX-PARSE-001",
                    "use `= expression;` on a non-test function returning Bool, U8, U32, U64 or I64 with only value parameters, reserving `result` for the return value",
                    eq.span,
                );
                return None;
            }
            self.expression_body(eq.span, &mut ensures)?
        } else {
            self.parse_block()?
        };
        let span = self.node_span(start, body.span);
        let id = self.next_id();
        Some(FnDecl {
            id,
            span,
            name,
            is_pub,
            is_test,
            params,
            ret,
            requires,
            ensures,
            body,
        })
    }

    fn expression_body(&mut self, at: Span, ensures: &mut Vec<Expr>) -> Option<Block> {
        let value = self.parse_expr();
        let span = at.merge(self.expect_punct(";")?.span);
        let result = Expr {
            id: self.next_id(),
            span: Span {
                end: at.start,
                ..at
            },
            kind: ExprKind::Ident {
                name: "result".into(),
            },
        };
        let mut rule = value.clone();
        self.mark_generated(&mut rule);
        ensures.push(self.generated_binary(BinOp::Eq, result, rule, at));
        Some(Block {
            id: self.next_id(),
            span,
            stmts: vec![Stmt {
                id: self.next_id(),
                span,
                kind: StmtKind::Return { value },
            }],
        })
    }

    // The contract and executable expression must have independent type entries.
    // Only the source expression can be targeted by axiomc patch.
    fn mark_generated(&mut self, e: &mut Expr) {
        e.id = self.next_id();
        e.span.end = e.span.start;
        match &mut e.kind {
            ExprKind::If {
                cond,
                then_value,
                else_value,
            } => {
                self.mark_generated(cond);
                self.mark_generated(then_value);
                self.mark_generated(else_value);
            }
            ExprKind::Field { base, .. } => self.mark_generated(base),
            ExprKind::Call { callee, args } => {
                self.mark_generated(callee);
                for arg in args {
                    self.mark_generated(arg);
                }
            }
            ExprKind::StructLit { fields, .. } => {
                for field in fields {
                    self.mark_generated(&mut field.value);
                }
            }
            ExprKind::EnumCtor { payload, .. } => {
                if let Some(expr) = payload {
                    self.mark_generated(expr);
                }
            }
            ExprKind::Binary { left, right, .. }
            | ExprKind::Index {
                base: left,
                index: right,
            } => {
                self.mark_generated(left);
                self.mark_generated(right);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::Try { expr }
            | ExprKind::Paren { inner: expr } => self.mark_generated(expr),
            ExprKind::IntLit { .. }
            | ExprKind::FloatLit { .. }
            | ExprKind::BoolLit { .. }
            | ExprKind::StrLit { .. }
            | ExprKind::BytesLit { .. }
            | ExprKind::Unit
            | ExprKind::Ident { .. } => {}
        }
    }

    fn parse_param(&mut self) -> Option<Param> {
        let start = self.peek().span;
        let id = self.next_id();
        if self.eat_kw("region").is_some() {
            let (name, end) = self.expect_ident()?;
            return Some(Param::Region {
                id,
                span: start.merge(end),
                name,
            });
        }
        // A capability introduces a binding. A colon directly after
        // `cap` instead declares an ordinary parameter with that name.
        if matches!(self.peek_tok(), Tok::Ident(name) if name == "cap")
            && matches!(self.peek_at(1), Tok::Ident(_))
        {
            self.bump();
            let (name, _) = self.expect_ident()?;
            self.expect_punct(":")?;
            let (cap, end) = self.expect_ident()?;
            return Some(Param::Cap {
                id,
                span: start.merge(end),
                name,
                cap,
            });
        }
        let (name, _) = self.expect_ident()?;
        self.expect_punct(":")?;
        let ty = self.parse_type()?;
        let span = start.merge(ty.span);
        Some(Param::Value { id, span, name, ty })
    }

    fn parse_struct(&mut self, is_pub: bool, boundary: Option<String>) -> Option<StructDecl> {
        let start = self.tokens[self.pos.saturating_sub(1)].span;
        let (name, _) = self.expect_ident()?;
        self.expect_punct("{")?;
        let mut fields = Vec::new();
        while !self.check_punct("}") {
            if self.at_eof() {
                self.error("AX-PARSE-001", "unterminated struct", self.peek().span);
                break;
            }
            let field_start = self.peek().span;
            let id = self.next_id();
            let (fname, _) = self.expect_ident()?;
            self.expect_punct(":")?;
            let ty = self.parse_type()?;
            fields.push(Field {
                id,
                span: field_start.merge(ty.span),
                name: fname,
                ty,
            });
            if self.eat_punct(",").is_none() {
                break;
            }
        }
        let close = self.expect_punct("}")?;
        let mut invariants = Vec::new();
        let mut end_span = close.span;
        while self.eat_kw("invariant").is_some() {
            self.expect_punct("(")?;
            invariants.push(self.parse_expr());
            if let Some(rp) = self.expect_punct(")") {
                end_span = rp.span;
            }
        }
        let id = self.next_id();
        Some(StructDecl {
            id,
            span: start.merge(end_span),
            name,
            is_pub,
            boundary,
            fields,
            invariants,
        })
    }

    fn parse_enum(&mut self, is_pub: bool) -> Option<EnumDecl> {
        let start = self.tokens[self.pos.saturating_sub(1)].span;
        let (name, _) = self.expect_ident()?;
        self.expect_punct("{")?;
        let mut variants = Vec::new();
        while !self.check_punct("}") {
            if self.at_eof() {
                self.error("AX-PARSE-001", "unterminated enum", self.peek().span);
                break;
            }
            let vstart = self.peek().span;
            let id = self.next_id();
            let (vname, _) = self.expect_ident()?;
            let payload = if self.eat_punct("(").is_some() {
                let ty = self.parse_type()?;
                self.expect_punct(")")?;
                Some(ty)
            } else {
                None
            };
            let end = self.tokens[self.pos.saturating_sub(1)].span;
            variants.push(Variant {
                id,
                span: vstart.merge(end),
                name: vname,
                payload,
            });
            if self.eat_punct(",").is_none() {
                break;
            }
        }
        let close = self.expect_punct("}")?;
        let id = self.next_id();
        Some(EnumDecl {
            id,
            span: start.merge(close.span),
            name,
            is_pub,
            variants,
        })
    }

    fn parse_type_alias(&mut self, is_pub: bool) -> Option<TypeAliasDecl> {
        let start = self.tokens[self.pos.saturating_sub(1)].span;
        let (name, _) = self.expect_ident()?;
        self.expect_punct("=")?;
        let base = self.parse_type()?;
        let predicate = if self.eat_kw("where").is_some() {
            self.expect_punct("(")?;
            let pred = self.parse_expr();
            self.expect_punct(")")?;
            Some(pred)
        } else {
            None
        };
        let semi = self.expect_punct(";")?;
        let id = self.next_id();
        Some(TypeAliasDecl {
            id,
            span: start.merge(semi.span),
            name,
            is_pub,
            base,
            predicate,
        })
    }

    fn type_close(&mut self) -> Option<Token> {
        if self.check_punct(">") {
            let span = self.peek().span;
            if let Some(edits) = &mut self.edits {
                edits.push((span, "]".into()));
                return Some(self.bump());
            }
        }
        self.expect_punct("]")
    }

    fn parse_type(&mut self) -> Option<TypeExpr> {
        let start = self.peek().span;
        let id = self.next_id();
        let kind = match self.peek_tok().clone() {
            // Region qualifiers are special only in a type followed by a region.
            Tok::Ident(name)
                if matches!(name.as_str(), "own" | "borrow")
                    && matches!(self.peek_at(1), Tok::Punct("[")) =>
            {
                let is_own = name == "own";
                self.bump();
                self.expect_punct("[")?;
                let (region, _) = self.expect_ident()?;
                self.expect_punct("]")?;
                let inner = self.parse_type()?;
                if is_own {
                    TypeKind::Own {
                        region,
                        inner: Box::new(inner),
                    }
                } else {
                    TypeKind::Borrow {
                        region,
                        inner: Box::new(inner),
                    }
                }
            }
            Tok::Ident(name) => {
                self.bump();
                if self.edits.is_some() && !name.bytes().any(|b| b.is_ascii_uppercase()) {
                    if let Some(canonical) = [
                        "U8", "U32", "U64", "I64", "F64", "Bool", "Str", "Bytes", "Unit",
                    ]
                    .into_iter()
                    .find(|ty| ty.eq_ignore_ascii_case(&name))
                    {
                        self.type_edits.push((start, canonical));
                    }
                }
                match name.as_str() {
                    "List" | "Option" => {
                        self.expect_punct("[")?;
                        let elem = self.parse_type()?;
                        let end = self.type_close()?;
                        let kind = if name == "List" {
                            TypeKind::List {
                                elem: Box::new(elem),
                            }
                        } else {
                            TypeKind::Option {
                                elem: Box::new(elem),
                            }
                        };
                        return Some(TypeExpr {
                            id,
                            span: start.merge(end.span),
                            kind,
                        });
                    }
                    "Result" => {
                        self.expect_punct("[")?;
                        let ok = self.parse_type()?;
                        self.expect_punct(",")?;
                        let err = self.parse_type()?;
                        let end = self.type_close()?;
                        return Some(TypeExpr {
                            id,
                            span: start.merge(end.span),
                            kind: TypeKind::Result {
                                ok: Box::new(ok),
                                err: Box::new(err),
                            },
                        });
                    }
                    "Map" => {
                        self.expect_punct("[")?;
                        let key = self.parse_type()?;
                        self.expect_punct(",")?;
                        let value = self.parse_type()?;
                        let end = self.type_close()?;
                        return Some(TypeExpr {
                            id,
                            span: start.merge(end.span),
                            kind: TypeKind::Map {
                                key: Box::new(key),
                                value: Box::new(value),
                            },
                        });
                    }
                    _ => TypeKind::Name { name },
                }
            }
            other => {
                self.error(
                    "AX-PARSE-001",
                    format!("expected type, found {}", describe(&other)),
                    start,
                );
                self.bump();
                return None;
            }
        };
        let end = self.tokens[self.pos.saturating_sub(1)].span;
        Some(TypeExpr {
            id,
            span: start.merge(end),
            kind,
        })
    }

    // -- blocks & statements ------------------------------------------------

    fn parse_block(&mut self) -> Option<Block> {
        let open = self.expect_punct("{")?;
        let mut stmts = Vec::new();
        while !self.check_punct("}") {
            if self.at_eof() {
                self.error("AX-PARSE-001", "unterminated block", open.span);
                break;
            }
            let before = self.pos;
            match self.parse_stmt() {
                Some(stmt) => {
                    if self.edits.is_some()
                        && matches!(
                            stmt.kind,
                            StmtKind::If { .. }
                                | StmtKind::While { .. }
                                | StmtKind::For { .. }
                                | StmtKind::Match { .. }
                                | StmtKind::Region { .. }
                        )
                    {
                        if let Some(semi) = self.eat_punct(";") {
                            self.edits
                                .as_mut()
                                .unwrap()
                                .push((semi.span, String::new()));
                        }
                    }
                    stmts.push(stmt);
                }
                None => self.recover_in_block(),
            }
            if self.pos == before {
                self.bump();
            }
        }
        let close = self.expect_punct("}")?;
        let id = self.next_id();
        Some(Block {
            id,
            span: open.span.merge(close.span),
            stmts,
        })
    }

    fn recover_in_block(&mut self) {
        if !self.at_eof() {
            self.bump();
        }
        while !self.at_eof() {
            if self.check_punct(";") {
                self.bump();
                return;
            }
            if self.check_punct("}") {
                return;
            }
            self.bump();
        }
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        let start = self.peek().span;
        let id = self.next_id();

        if self.eat_kw("let").is_some() {
            let (mut name, name_span) = self.expect_ident()?;
            if name == "mut" && matches!(self.peek_tok(), Tok::Ident(_)) {
                if let Some(edits) = &mut self.edits {
                    edits.push((name_span, String::new()));
                    name = self.expect_ident()?.0;
                } else {
                    self.error(
                        "AX-PARSE-010",
                        "remove `mut` from `let mut`. A typed binding supports reassignment, e.g. `let x: U64 = 0; x = 1;`",
                        start,
                    );
                    return None;
                }
            }
            let ty = if self.eat_punct(":").is_some() {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect_punct("=")?;
            let init = self.parse_expr();
            let semi = self.expect_punct(";")?;
            return Some(Stmt {
                id,
                span: start.merge(semi.span),
                kind: StmtKind::Let { name, ty, init },
            });
        }

        if self.eat_kw("return").is_some() {
            let value = self.parse_expr();
            let semi = self.expect_punct(";")?;
            return Some(Stmt {
                id,
                span: start.merge(semi.span),
                kind: StmtKind::Return { value },
            });
        }

        if self.eat_kw("break").is_some() {
            let semi = self.expect_punct(";")?;
            return Some(Stmt {
                id,
                span: start.merge(semi.span),
                kind: StmtKind::Break,
            });
        }

        if self.eat_kw("continue").is_some() {
            let semi = self.expect_punct(";")?;
            return Some(Stmt {
                id,
                span: start.merge(semi.span),
                kind: StmtKind::Continue,
            });
        }

        if self.eat_kw("if").is_some() {
            return self.parse_if_stmt(id, start);
        }

        if self.eat_kw("while").is_some() {
            self.expect_punct("(")?;
            let cond = self.parse_expr();
            self.expect_punct(")")?;
            let mut invariants = Vec::new();
            let mut decreases = None;
            loop {
                if self.eat_kw("invariant").is_some() {
                    self.expect_punct("(")?;
                    invariants.push(self.parse_expr());
                    self.expect_punct(")")?;
                } else if self.eat_kw("decreases").is_some() {
                    self.expect_punct("(")?;
                    let expr = self.parse_expr();
                    self.expect_punct(")")?;
                    decreases = Some(expr);
                } else {
                    break;
                }
                self.repair_clause_terminator();
            }
            let body = self.parse_block()?;
            return Some(Stmt {
                id,
                span: start.merge(body.span),
                kind: StmtKind::While {
                    cond,
                    invariants,
                    decreases,
                    body,
                },
            });
        }

        if self.eat_kw("for").is_some() {
            let (item, _) = self.expect_ident()?;
            if self.eat_kw("in").is_none() {
                self.error("AX-PARSE-001", "expected `in`", self.peek().span);
                return None;
            }
            self.expect_punct("(")?;
            let iter = self.parse_expr();
            self.expect_punct(")")?;
            let body = self.parse_block()?;
            return Some(Stmt {
                id,
                span: start.merge(body.span),
                kind: StmtKind::For { item, iter, body },
            });
        }

        if self.eat_kw("match").is_some() {
            self.expect_punct("(")?;
            let subject = self.parse_expr();
            if self.eat_punct(",").is_some() {
                return self.parse_pair_match(start, id, subject);
            }
            self.expect_punct(")")?;
            self.expect_punct("{")?;
            let mut arms = Vec::new();
            while !self.check_punct("}") {
                if self.at_eof() {
                    self.error("AX-PARSE-001", "unterminated match", start);
                    break;
                }
                arms.push(self.parse_match_arm()?);
                // Trailing comma after a block-bodied match arm is optional.
                let _ = self.eat_punct(",");
            }
            let close = self.expect_punct("}")?;
            return Some(Stmt {
                id,
                span: start.merge(close.span),
                kind: StmtKind::Match { subject, arms },
            });
        }

        if self.eat_kw("region").is_some() {
            let (name, _) = self.expect_ident()?;
            let body = self.parse_block()?;
            return Some(Stmt {
                id,
                span: start.merge(body.span),
                kind: StmtKind::Region { name, body },
            });
        }

        // Assignment: `name = expr;`
        if let Tok::Ident(name) = self.peek_tok().clone() {
            if matches!(self.peek_at(1), Tok::Punct("=")) {
                self.bump();
                self.bump();
                let value = self.parse_expr();
                let semi = self.expect_punct(";")?;
                return Some(Stmt {
                    id,
                    span: start.merge(semi.span),
                    kind: StmtKind::Assign { name, value },
                });
            }
        }

        // Expression statement.
        let expr = self.parse_expr();
        if self.check_punct("++") {
            let span = self.peek().span;
            if let (Some(edits), ExprKind::Ident { name }) = (&mut self.edits, &expr.kind) {
                edits.push((span, format!(" = {name} + 1")));
            } else {
                self.error(
                    "AX-PARSE-011",
                    "postfix `++` is not part of Axiom; write `x = x + 1;`",
                    self.peek().span,
                );
            }
            self.bump();
        }
        let semi = self.expect_punct(";")?;
        Some(Stmt {
            id,
            span: start.merge(semi.span),
            kind: StmtKind::ExprStmt { expr },
        })
    }

    fn parse_if_stmt(&mut self, id: NodeId, start: Span) -> Option<Stmt> {
        self.expect_punct("(")?;
        let cond = self.parse_expr();
        self.expect_punct(")")?;
        let then_block = self.parse_block()?;
        let else_block = if self.eat_kw("else").is_some() {
            if self.eat_kw("if").is_some() {
                let nested_start = self.tokens[self.pos.saturating_sub(1)].span;
                let nested_id = self.next_id();
                let nested = self.parse_if_stmt(nested_id, nested_start)?;
                let block_id = self.next_id();
                Some(Block {
                    id: block_id,
                    span: nested.span,
                    stmts: vec![nested],
                })
            } else {
                Some(self.parse_block()?)
            }
        } else {
            None
        };
        let end = else_block
            .as_ref()
            .map(|b| b.span)
            .unwrap_or(then_block.span);
        Some(Stmt {
            id,
            span: start.merge(end),
            kind: StmtKind::If {
                cond,
                then_block,
                else_block,
            },
        })
    }

    // Lower disjoint integer rows to ordinary checked branches. Only identifiers
    // can be repeated in guards, so calls and other effects are never duplicated.
    fn parse_pair_match(&mut self, start: Span, id: NodeId, first: Expr) -> Option<Stmt> {
        let ExprKind::Ident { name } = first.kind else {
            self.error(
                "AX-PARSE-001",
                "pair match needs two variable names",
                first.span,
            );
            return None;
        };
        let second = self.expect_ident()?;
        if name == second.0 {
            self.error(
                "AX-PARSE-001",
                "pair match needs distinct variables",
                second.1,
            );
            return None;
        }
        self.expect_punct(")")?;
        self.expect_punct("{")?;
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        while self.check_punct("(") {
            let row = self.bump().span;
            // Each row adds one level to the lowered branch tree.
            if rows.len() == 32 {
                self.error("AX-PARSE-001", "pair match supports up to 32 rows", row);
                return None;
            }
            let (a, left) = self.pair_key(&name, first.span)?;
            self.expect_punct(",")?;
            let (b, right) = self.pair_key(&second.0, second.1)?;
            self.expect_punct(")")?;
            if !seen.insert((a, b)) {
                self.error(
                    "AX-PARSE-001",
                    format!("duplicate transition ({a}, {b})"),
                    row,
                );
                return None;
            }
            self.expect_punct("=>")?;
            let body = self.parse_block()?;
            self.eat_punct(",");
            let cond = self.generated_binary(BinOp::And, left, right, row);
            rows.push((row, cond, body));
        }
        if rows.is_empty() || !matches!(self.peek_tok(), Tok::Ident(s) if s == "_") {
            self.error(
                "AX-PARSE-001",
                "pair match needs integer rows and a final `_ => { ... }`",
                self.peek().span,
            );
            return None;
        }
        self.bump();
        self.expect_punct("=>")?;
        let mut fallback = self.parse_block()?;
        self.eat_punct(",");
        let end = self.expect_punct("}")?.span;
        while let Some((row, cond, then_block)) = rows.pop() {
            let outer = rows.is_empty();
            let stmt = Stmt {
                id: if outer { id } else { self.next_id() },
                span: if outer { start } else { row }.merge(end),
                kind: StmtKind::If {
                    cond,
                    then_block,
                    else_block: Some(fallback),
                },
            };
            if outer {
                return Some(stmt);
            }
            fallback = Block {
                id: self.next_id(),
                span: stmt.span,
                stmts: vec![stmt],
            };
        }
        None
    }

    fn pair_key(&mut self, name: &str, origin: Span) -> Option<(u64, Expr)> {
        let Tok::Int(value) = *self.peek_tok() else {
            self.error(
                "AX-PARSE-001",
                "expected a nonnegative integer in a transition pair",
                self.peek().span,
            );
            return None;
        };
        let span = self.bump().span;
        let var = Expr {
            id: self.next_id(),
            span: Span {
                end: origin.start,
                ..origin
            },
            kind: ExprKind::Ident {
                name: name.to_owned(),
            },
        };
        let key = Expr {
            id: self.next_id(),
            span,
            kind: ExprKind::IntLit { value },
        };
        Some((value, self.generated_binary(BinOp::Eq, var, key, span)))
    }

    fn generated_binary(&mut self, op: BinOp, left: Expr, right: Expr, at: Span) -> Expr {
        // A generated expression has a diagnostic location but no patchable source text.
        Expr {
            id: self.next_id(),
            span: Span {
                end: at.start,
                ..at
            },
            kind: ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
        }
    }

    fn parse_match_arm(&mut self) -> Option<MatchArm> {
        let start = self.peek().span;
        let pattern = self.parse_pattern()?;
        self.expect_punct("=>")?;
        let body = self.parse_block()?;
        let id = self.next_id();
        Some(MatchArm {
            id,
            span: start.merge(body.span),
            pattern,
            body,
        })
    }

    fn parse_pattern(&mut self) -> Option<Pattern> {
        let token = self.peek().clone();
        match token.tok {
            Tok::Ident(name) if name == "_" => {
                self.bump();
                Some(Pattern::Wildcard)
            }
            Tok::Int(value) => {
                self.bump();
                Some(Pattern::IntLit { value })
            }
            Tok::Str(value) => {
                self.bump();
                Some(Pattern::StrLit { value })
            }
            Tok::Kw("true") => {
                self.bump();
                Some(Pattern::BoolLit { value: true })
            }
            Tok::Kw("false") => {
                self.bump();
                Some(Pattern::BoolLit { value: false })
            }
            Tok::Ident(name) => {
                self.bump();
                if self.eat_punct("::").is_some() {
                    let (variant, _) = self.expect_ident()?;
                    let payload = if self.eat_punct("(").is_some() {
                        let inner = self.parse_pattern()?;
                        self.expect_punct(")")?;
                        Some(Box::new(inner))
                    } else {
                        None
                    };
                    return Some(Pattern::Variant {
                        enum_name: Some(name),
                        variant,
                        payload,
                    });
                }
                if self.eat_punct("(").is_some() {
                    let inner = self.parse_pattern()?;
                    self.expect_punct(")")?;
                    return Some(Pattern::Variant {
                        enum_name: None,
                        variant: name,
                        payload: Some(Box::new(inner)),
                    });
                }
                let first = name.chars().next().unwrap_or('_');
                if first.is_uppercase() {
                    Some(Pattern::Variant {
                        enum_name: None,
                        variant: name,
                        payload: None,
                    })
                } else {
                    Some(Pattern::Binding { name })
                }
            }
            other => {
                self.error(
                    "AX-PARSE-001",
                    format!("expected pattern, found {}", describe(&other)),
                    token.span,
                );
                None
            }
        }
    }

    // -- expressions --------------------------------------------------------

    fn repair_clause_terminator(&mut self) {
        if self.edits.is_some() && self.check_punct(";") {
            let semi = self.bump();
            self.edits
                .as_mut()
                .unwrap()
                .push((semi.span, String::new()));
        }
    }

    fn parse_expr(&mut self) -> Expr {
        let mut start = self.peek().span;
        let mut expr = self.parse_binary(1);
        // Recovery only. Implication binds more loosely than "or". Chained
        // implications A ==> B ==> C become (not A) or (not B) or C.
        while self.edits.is_some()
            && (self.check_punct("==>")
                || matches!(self.peek_tok(), Tok::Ident(name) if name == "implies"))
        {
            let operator = self.bump();
            let edits = self.edits.as_mut().expect("recovery-only token");
            start.end = start.start;
            edits.push((start, "not (".into()));
            edits.push((operator.span, ") or ".into()));
            start = self.peek().span;
            expr = self.parse_binary(1);
        }
        expr
    }

    fn peek_binop(&self) -> Option<(BinOp, u8)> {
        match self.peek_tok() {
            Tok::Punct("+") => Some((BinOp::Add, 5)),
            Tok::Punct("-") => Some((BinOp::Sub, 5)),
            Tok::Punct("*") => Some((BinOp::Mul, 6)),
            Tok::Punct("/") => Some((BinOp::Div, 6)),
            Tok::Punct("%") => Some((BinOp::Mod, 6)),
            Tok::Punct("==") => Some((BinOp::Eq, 3)),
            Tok::Punct("!=") => Some((BinOp::Ne, 3)),
            Tok::Punct("<") => Some((BinOp::Lt, 4)),
            Tok::Punct("<=") => Some((BinOp::Le, 4)),
            Tok::Punct(">") => Some((BinOp::Gt, 4)),
            Tok::Punct(">=") => Some((BinOp::Ge, 4)),
            Tok::Kw("and") => Some((BinOp::And, 2)),
            Tok::Kw("or") => Some((BinOp::Or, 1)),
            _ => None,
        }
    }

    fn parse_binary(&mut self, min_prec: u8) -> Expr {
        let mut left = self.parse_unary();
        while let Some((op, prec)) = self.peek_binop() {
            if prec < min_prec {
                break;
            }
            self.bump();
            let right = self.parse_binary(prec + 1);
            let span = left.span.merge(right.span);
            let id = self.next_id();
            left = Expr {
                id,
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        left
    }

    fn parse_unary(&mut self) -> Expr {
        let start = self.peek().span;
        if self.eat_punct("-").is_some() {
            let inner = self.parse_unary();
            let id = self.next_id();
            return Expr {
                id,
                span: start.merge(inner.span),
                kind: ExprKind::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(inner),
                },
            };
        }
        if self.eat_kw("not").is_some() {
            let inner = self.parse_unary();
            let id = self.next_id();
            return Expr {
                id,
                span: start.merge(inner.span),
                kind: ExprKind::Unary {
                    op: UnOp::Not,
                    expr: Box::new(inner),
                },
            };
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Expr {
        let mut expr = self.parse_primary();
        loop {
            if self.check_punct(".") {
                self.bump();
                let (field, end) = match self.expect_ident() {
                    Some(v) => v,
                    None => break,
                };
                let id = self.next_id();
                let span = expr.span.merge(end);
                expr = Expr {
                    id,
                    span,
                    kind: ExprKind::Field {
                        base: Box::new(expr),
                        field,
                    },
                };
            } else if self.check_punct("[") {
                self.bump();
                let index = self.parse_expr();
                let close = match self.expect_punct("]") {
                    Some(t) => t,
                    None => break,
                };
                let id = self.next_id();
                let span = expr.span.merge(close.span);
                expr = Expr {
                    id,
                    span,
                    kind: ExprKind::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                    },
                };
            } else if self.check_punct("(") {
                self.bump();
                let mut args = Vec::new();
                if !self.check_punct(")") {
                    loop {
                        args.push(self.parse_expr());
                        if self.eat_punct(",").is_none() {
                            break;
                        }
                        if self.check_punct(")") {
                            break;
                        }
                    }
                }
                let close = match self.expect_punct(")") {
                    Some(t) => t,
                    None => break,
                };
                let id = self.next_id();
                let span = expr.span.merge(close.span);
                expr = Expr {
                    id,
                    span,
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                };
            } else if self.check_punct("?") {
                let q = self.bump();
                if matches!(
                    self.peek_tok(),
                    Tok::Int(_)
                        | Tok::Float(_)
                        | Tok::Str(_)
                        | Tok::Bytes(_)
                        | Tok::Ident(_)
                        | Tok::Kw("true")
                        | Tok::Kw("false")
                        | Tok::Kw("not")
                        | Tok::Punct("(")
                ) {
                    self.error(
                        "AX-PARSE-003",
                        "ternary `? :` operator is forbidden; use `if (cond) { ... } else { ... }`",
                        q.span,
                    );
                    break;
                }
                let id = self.next_id();
                let span = expr.span.merge(q.span);
                expr = Expr {
                    id,
                    span,
                    kind: ExprKind::Try {
                        expr: Box::new(expr),
                    },
                };
            } else {
                break;
            }
        }
        expr
    }

    fn parse_if_value(&mut self, start: Span, id: NodeId) -> Option<Expr> {
        self.expect_punct("(")?;
        let cond = Box::new(self.parse_expr());
        self.expect_punct(")")?;
        self.expect_punct("{")?;
        let then_value = Box::new(self.parse_expr());
        self.expect_punct("}")?;
        if self.eat_kw("else").is_none() {
            self.error(
                "AX-PARSE-001",
                "an if expression needs an else value",
                self.peek().span,
            );
            return None;
        }
        let (else_value, end) = if let Some(next) = self.eat_kw("if") {
            let id = self.next_id();
            let nested = self.parse_if_value(next.span, id)?;
            let end = nested.span;
            (nested, end)
        } else {
            self.expect_punct("{")?;
            let value = self.parse_expr();
            (value, self.expect_punct("}")?.span)
        };
        Some(Expr {
            id,
            span: start.merge(end),
            kind: ExprKind::If {
                cond,
                then_value,
                else_value: Box::new(else_value),
            },
        })
    }

    fn parse_primary(&mut self) -> Expr {
        let token = self.peek().clone();
        let id = self.next_id();
        match token.tok {
            Tok::Kw("if") => {
                self.bump();
                self.parse_if_value(token.span, id)
                    .unwrap_or_else(|| self.error_expr(token.span, id))
            }
            Tok::Int(value) => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::IntLit { value },
                }
            }
            Tok::Float(value) => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::FloatLit { value },
                }
            }
            Tok::Str(value) => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::StrLit { value },
                }
            }
            Tok::Bytes(value) => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::BytesLit { value },
                }
            }
            Tok::Kw("true") => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::BoolLit { value: true },
                }
            }
            Tok::Kw("false") => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::BoolLit { value: false },
                }
            }
            Tok::Punct("(") => {
                self.bump();
                if let Some(close) = self.eat_punct(")") {
                    return Expr {
                        id,
                        span: token.span.merge(close.span),
                        kind: ExprKind::Unit,
                    };
                }
                let inner = self.parse_expr();
                let close_span = self.expect_punct(")").map(|t| t.span).unwrap_or(token.span);
                Expr {
                    id,
                    span: token.span.merge(close_span),
                    kind: ExprKind::Paren {
                        inner: Box::new(inner),
                    },
                }
            }
            Tok::Kw("self") => {
                self.bump();
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::Ident {
                        name: "self".to_string(),
                    },
                }
            }
            Tok::Ident(name) => {
                self.bump();
                if (name == "forall" || name == "exists") && self.check_punct("(") {
                    let mut diag = Diagnostic::error(
                        "AX-PARSE-002",
                        "parse_error",
                        format!(
                            "quantifier `{name}` is not supported; express collection frame conditions using quantifier-free equality (e.g., `updated == map_insert(m, k, v)`)"
                        ),
                    )
                    .at(id, token.span)
                    .with_fix_kind("use_quantifier_free_equality");
                    diag.file = self.file.clone();
                    self.diagnostics.push(diag);
                }
                if self.check_punct("{") {
                    return self.parse_struct_literal(name, token.span, id);
                }
                if self.check_punct("::") {
                    self.bump();
                    let (variant, _end) = match self.expect_ident() {
                        Some(v) => v,
                        None => return self.error_expr(token.span, id),
                    };
                    let payload = if self.eat_punct("(").is_some() {
                        let inner = self.parse_expr();
                        self.expect_punct(")");
                        Some(Box::new(inner))
                    } else {
                        None
                    };
                    let end = self.tokens[self.pos.saturating_sub(1)].span;
                    return Expr {
                        id,
                        span: token.span.merge(end),
                        kind: ExprKind::EnumCtor {
                            enum_name: Some(name),
                            variant,
                            payload,
                        },
                    };
                }
                if matches!(name.as_str(), "Some" | "Ok" | "Err") && self.check_punct("(") {
                    self.bump();
                    let inner = self.parse_expr();
                    let close_span = self.expect_punct(")").map(|t| t.span).unwrap_or(token.span);
                    return Expr {
                        id,
                        span: token.span.merge(close_span),
                        kind: ExprKind::EnumCtor {
                            enum_name: None,
                            variant: name,
                            payload: Some(Box::new(inner)),
                        },
                    };
                }
                if name == "None" {
                    return Expr {
                        id,
                        span: token.span,
                        kind: ExprKind::EnumCtor {
                            enum_name: None,
                            variant: name,
                            payload: None,
                        },
                    };
                }
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::Ident { name },
                }
            }
            other => {
                self.error(
                    "AX-PARSE-001",
                    format!("expected expression, found {}", describe(&other)),
                    token.span,
                );
                if !matches!(other, Tok::Eof) {
                    self.bump();
                }
                Expr {
                    id,
                    span: token.span,
                    kind: ExprKind::Unit,
                }
            }
        }
    }

    fn error_expr(&mut self, span: Span, id: NodeId) -> Expr {
        Expr {
            id,
            span,
            kind: ExprKind::Unit,
        }
    }

    fn parse_struct_literal(&mut self, name: String, start: Span, id: NodeId) -> Expr {
        self.expect_punct("{");
        let mut fields = Vec::new();
        while !self.check_punct("}") {
            if self.at_eof() {
                self.error("AX-PARSE-001", "unterminated struct literal", start);
                break;
            }
            let (fname, _) = match self.expect_ident() {
                Some(v) => v,
                None => break,
            };
            self.expect_punct(":");
            let value = self.parse_expr();
            fields.push(FieldInit { name: fname, value });
            if self.eat_punct(",").is_none() {
                break;
            }
        }
        let close = self.expect_punct("}").unwrap_or(Token {
            tok: Tok::Punct("}"),
            span: start,
        });
        Expr {
            id,
            span: start.merge(close.span),
            kind: ExprKind::StructLit { name, fields },
        }
    }
}

fn describe(tok: &Tok) -> String {
    match tok {
        Tok::Ident(name) => format!("identifier `{name}`"),
        Tok::Int(v) => format!("integer `{v}`"),
        Tok::Float(v) => format!("float `{v}`"),
        Tok::Str(_) => "string literal".to_string(),
        Tok::Bytes(_) => "bytes literal".to_string(),
        Tok::Kw(k) => format!("keyword `{k}`"),
        Tok::Punct(p) => format!("`{p}`"),
        Tok::Eof => "end of input".to_string(),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_only_recognized_tokens_and_preserves_trivia() {
        let source = concat!(
            "// π Map[Str, U64>\r\n",
            "fn bump(xs: Map[Str, List[U64>>, n: U64) -> Str\r\n",
            "    requires (n > 0) {\r\n",
            "    let mut i: U64 = 0;\r\n",
            "    if (n > i) { i++; }; // keep this\r\n",
            "    return \"let mut i++; };\";\r\n",
            "}"
        );
        assert!(!parse(source).diagnostics.is_empty());
        let (fixed, edits) = fix_syntax(source).unwrap();
        assert_eq!(edits.len(), 5);
        assert_eq!(
            fixed,
            source
                .replace("List[U64>>", "List[U64]]")
                .replace("let mut i:", "let  i:")
                .replace("{ i++; };", "{ i = i + 1; }")
        );
        assert!(parse(&fixed).diagnostics.is_empty());
        assert_eq!(fix_syntax(&fixed).unwrap(), (fixed, Vec::new()));
    }

    #[test]
    fn repairs_boolean_tokens_only_in_fix_mode() {
        let src = r#"fn f(a: Bool,b: Bool) -> Bool {
            let mut s = "&& ! ||"; // ! && ||
            return !a&&b||s != "";
        }"#;
        assert!(!parse(src).diagnostics.is_empty());
        let (fixed, edits) = fix_syntax(src).unwrap();
        assert_eq!(edits.len(), 4);
        assert_eq!(
            fixed,
            src.replace("let mut", "let ")
                .replace("!a&&b||", " not a and b or ")
        );
        assert!(fix_syntax("fn f(x: Bool) -> Bool { return x!; }").is_err());
        assert!(fix_syntax("fn f(x: Bool) -> Bool { return x & !x; }").is_err());
    }

    #[test]
    fn repair_preserves_custom_type_names_and_imports() {
        for source in [
            "fn f(x: bool) -> bool { return x; } type bool = U64;",
            "struct bool { flag: Bool } fn f(x: bool) -> bool { return x; }",
            "enum bool { True, False } fn f(x: bool) -> bool { return x; }",
            r#"import "types.ax"; fn f(x: bool) -> bool { return x; }"#,
        ] {
            assert_eq!(fix_syntax(source).unwrap(), (source.to_owned(), Vec::new()));
        }
        let source = "fn f(bool: u8) -> Option[u8] { let a: bool = true; return Some(bool); }";
        assert_eq!(
            fix_syntax(source).unwrap().0,
            "fn f(bool: U8) -> Option[U8] { let a: Bool = true; return Some(bool); }"
        );
    }

    #[test]
    fn repair_loop_clauses_and_implication_only_at_expression_boundaries() {
        let source = "fn f(a: Bool, b: Bool) -> Bool {
            while (false) invariant (!a || b ==> a ==> b); decreases (0); {}
            return a != b;
        }";
        assert!(!parse(source).diagnostics.is_empty());
        let (fixed, _) = fix_syntax(source).unwrap();
        assert!(
            fixed.contains("not ( not a  or  b ) or  not (a ) or  b"),
            "{fixed}"
        );
        assert!(fixed.contains("return a != b;"));
        assert_eq!(fix_syntax(&fixed).unwrap(), (fixed, Vec::new()));
        assert!(fix_syntax("fn f() -> Bool { return true ==> ; }").is_err());
        assert!(fix_syntax("fn f() -> Bool { return true;; }").is_err());
    }

    #[test]
    fn repairs_contract_separators_and_contextual_implication() {
        let source = "fn f(a: Bool, b: Bool) -> Bool requires (a); ensures (a or b implies result); { return a; }";
        assert!(!parse(source).diagnostics.is_empty());
        let fixed = fix_syntax(source).unwrap().0;
        assert_eq!(fixed, "fn f(a: Bool, b: Bool) -> Bool requires (a) ensures (not (a or b ) or  result) { return a; }");
        assert_eq!(fix_syntax(&fixed).unwrap(), (fixed, Vec::new()));
        let valid = "fn implies(implies: Bool) -> Bool { return implies; }";
        assert_eq!(fix_syntax(valid).unwrap(), (valid.to_owned(), Vec::new()));
        assert!(fix_syntax("fn f() -> Bool ensures (true implies); { return true; }").is_err());
        assert!(fix_syntax("fn f() -> Bool ensures (true);; { return true; }").is_err());
    }

    #[test]
    fn fixes_leave_valid_bindings_and_required_semicolons_intact() {
        let source = "struct S { x: U64 } fn f() -> S { let mut: U64 = 0; return S { x: mut }; }";
        assert_eq!(fix_syntax(source).unwrap(), (source.to_owned(), Vec::new()));
    }

    #[test]
    fn unresolved_errors_prevent_partial_fixes() {
        for source in [
            "fn f(xs: List[U64>) -> U64 { return 1 }",
            "fn f(xs: List[U64>) -> U64 { return $; }",
            "fn f() -> U64 { let mut x: = 1; return x; }",
            "fn f(x: U64) -> U64 { return x++; }",
            "fn f(x: U64) -> U64 { if (x > 0) { return 1; };; return 0; }",
            "fn f(x: U64) -> U64 { x + x++; return x; }",
        ] {
            assert!(fix_syntax(source).is_err(), "{source}");
        }
    }

    fn ok(source: &str) -> Program {
        let out = parse(source);
        assert!(
            out.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            out.diagnostics
        );
        out.program
    }

    #[test]
    fn parses_minimal_function() {
        let program = ok("fn add(a: U64, b: U64) -> U64 { return a + b; }");
        assert_eq!(program.items.len(), 1);
        match &program.items[0] {
            Item::Fn(f) => {
                assert_eq!(f.name, "add");
                assert_eq!(f.params.len(), 2);
            }
            other => panic!("expected fn, got {other:?}"),
        }
    }

    #[test]
    fn explains_mixed_language_syntax_without_accepting_it() {
        for (src, hint) in [
            (
                "fn f(xs: Map[Str, U64>) -> Unit { return (); }",
                "Map[Str, U64]",
            ),
            (
                "fn f(a: Bool) -> Bool ensures (a implies result) { return a; }",
                "not (A) or (B)",
            ),
            (
                "fn f() -> U64 { let mut x: U64 = 0; return x; }",
                "remove `mut`",
            ),
            (
                "fn f(v: Option[U64]) -> U64 { match v { Some(x) => { return x; }, None => { return 0; } } }",
                "match (value)",
            ),
            (
                "fn f(c: Bool) -> U64 { if c { return 1; } else { return 0; } }",
                "if (cond)",
            ),
            (
                "fn f(n: U64) -> U64 { let i: U64 = 0; while i < n { i = i + 1; } return i; }",
                "while (cond)",
            ),
        ] {
            let out = parse(src);
            assert!(
                out.diagnostics.iter().any(|d| d.message.contains(hint)),
                "{:?}",
                out.diagnostics
            );
        }
        let valid = parse("fn f() -> U64 { let mut: U64 = 0; mut = 1; return mut; }");
        assert!(valid.diagnostics.is_empty());
    }

    #[test]
    fn accepts_unannotated_local_but_not_an_empty_annotation() {
        ok("fn f(y: U64) -> U64 { let x = y; return x; }");
        assert!(!parse("fn f() -> Bool { let x: = true; return x; }")
            .diagnostics
            .is_empty());
    }

    #[test]
    fn rejects_increment_operator() {
        let out = parse("fn f() -> U64 { let x: U64 = 0; x++; return x; }");
        assert!(out.diagnostics.iter().any(|d| d.id == "AX-PARSE-011"));
    }

    #[test]
    fn rejects_ternary() {
        let out = parse("fn f(b: Bool) -> U64 { return b ? 1 : 0; }");
        assert!(out.diagnostics.iter().any(|d| d.id == "AX-PARSE-003"));
    }

    #[test]
    fn parses_refinement_type() {
        let program = ok("type Title = Str where (utf8_len(self) >= 1);");
        match &program.items[0] {
            Item::TypeAlias(t) => {
                assert_eq!(t.name, "Title");
                assert!(t.predicate.is_some());
            }
            other => panic!("expected type alias, got {other:?}"),
        }
    }

    #[test]
    fn region_qualifiers_are_contextual() {
        ok("fn sum(own: U64) -> U64 { let borrow = own; return borrow; }");
        ok("fn f(region r, own: own[r] Str, borrow: borrow[r] Str) -> Unit { return (); }");
        for ty in ["own[] Str", "borrow[r Str", "own[r]"] {
            let result = parse(&format!("fn f(region r, x: {ty}) -> Unit {{ return (); }}"));
            assert!(!result.diagnostics.is_empty(), "{ty}");
        }
    }

    #[test]
    fn capability_marker_is_contextual() {
        let program = ok("fn limit(cap: U64, cap log: Logger) -> U64 { return cap; }");
        let Item::Fn(f) = &program.items[0] else {
            panic!("expected a function")
        };
        assert!(matches!(&f.params[0], Param::Value { name, .. } if name == "cap"));
        assert!(
            matches!(&f.params[1], Param::Cap { name, cap, .. } if name == "log" && cap == "Logger")
        );
        ok("fn f() -> U64 { let cap = 3; return cap; }");
        for args in ["cap", "cap log", "cap log Logger", "cap log:"] {
            assert!(!parse(&format!("fn f({args}) -> Unit {{ return (); }}"))
                .diagnostics
                .is_empty());
        }
    }

    #[test]
    fn parses_capability_and_region_params() {
        let program =
            ok("fn handle(region r, cap log: Logger, x: borrow[r] Str) -> Unit { return (); }");
        match &program.items[0] {
            Item::Fn(f) => {
                assert!(matches!(f.params[0], Param::Region { .. }));
                assert!(matches!(f.params[1], Param::Cap { .. }));
                assert!(matches!(f.params[2], Param::Value { .. }));
            }
            other => panic!("expected fn, got {other:?}"),
        }
    }

    #[test]
    fn parses_match_and_enums() {
        let source = r#"
enum Shape { Circle(F64), Square(F64), Point }

fn area(s: Shape) -> F64 {
    match (s) {
        Shape::Circle(radius) => { return 3.14 * radius * radius; },
        Shape::Square(side) => { return side * side; },
        Shape::Point => { return 0.0; },
    }
}
"#;
        let program = ok(source);
        assert_eq!(program.items.len(), 2);
    }

    #[test]
    fn parses_boundary_attr_and_struct_literal() {
        let program = ok(r#"
@boundary(json)
struct Article { id: U64, title: Str }

fn make() -> Article {
    return Article { id: 1, title: "hello" };
}
"#);
        match &program.items[0] {
            Item::Struct(s) => assert_eq!(s.boundary.as_deref(), Some("boundary")),
            other => panic!("expected struct, got {other:?}"),
        }
    }

    #[test]
    fn parses_contracts() {
        let program = ok(
            "fn safe_divide(a: I64, b: I64) -> I64 requires (b != 0) ensures (result * b <= a) { return a / b; }",
        );
        match &program.items[0] {
            Item::Fn(f) => {
                assert_eq!(f.requires.len(), 1);
                assert_eq!(f.ensures.len(), 1);
            }
            other => panic!("expected fn, got {other:?}"),
        }
    }

    #[test]
    fn never_panics_on_malformed_input() {
        // Deterministic pseudo-random fuzzing: the parser must always return,
        // with diagnostics, and never panic.
        let alphabet = b"fn let struct enum type where self region cap own borrow requires ensures if else while decreases for in match return true false and or not (){}[],;:.-=+*/%<>\"\\0123456789abcXYZ_@\n\t";
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..2_000 {
            let len = (next() % 160) as usize;
            let mut source = String::new();
            for _ in 0..len {
                let index = (next() as usize) % alphabet.len();
                source.push(alphabet[index] as char);
            }
            let _ = parse(&source);
        }
    }

    #[test]
    fn json_round_trip_is_lossless() {
        let program = ok("fn f(x: U64) -> U64 { if (x > 0) { return x; } else { return 0; } }");
        let json = serde_json::to_string(&program).expect("serialize");
        let decoded: Program = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(program, decoded);
    }

    #[test]
    fn match_arms_allow_optional_commas_and_quantifiers_give_actionable_error() {
        let _ = ok(r#"
enum S { A, B }
fn f(s: S) -> U64 {
    match (s) {
        S::A => { return 1; }
        S::B => { return 2; }
    }
}
"#);
        let parsed = parse(
            r#"
fn g(m: Map[Str, U64]) -> Bool
    ensures (forall (k: Str) (map_contains(m, k)))
{
    return true;
}
"#,
        );
        assert!(
            parsed.diagnostics.iter().any(|d| d.id == "AX-PARSE-002"),
            "{:?}",
            parsed.diagnostics
        );
    }

    #[test]
    fn predicate_lowering_keeps_source_nodes_distinct() {
        let parsed = parse("fn ok(x: U64) -> Bool requires (x > 0) = valid(x - 1) and (x <= 10);");
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let f = parsed.program.functions().next().unwrap();
        assert_eq!(f.requires.len(), 1);
        assert_eq!(f.ensures.len(), 1);
        let mut seen = std::collections::HashSet::new();
        parsed
            .program
            .visit_exprs(&mut |e| assert!(seen.insert(e.id)));
        axiom_ast::visit::visit_expr(&f.ensures[0], &mut |e| assert_eq!(e.span.start, e.span.end));
        for src in [
            "fn f() -> F64 = 0;",
            "fn f(x: Str) -> Str = x;",
            "fn f(result: U64) -> U64 = result;",
            "fn f(cap clock: Clock) -> U64 = clock_now();",
            "fn f(result: Bool) -> Bool = result;",
            "fn f(cap clock: Clock) -> Bool = true;",
            "fn f() -> Bool = true",
            "fn f() -> Bool = ;",
        ] {
            assert!(!parse(src).diagnostics.is_empty(), "{src}");
        }
    }

    #[test]
    fn parses_full_u64_max_literal() {
        let _ = ok(r#"
fn max_u64(x: U64) -> Bool {
    return x < 18446744073709551615;
}
"#);
    }
}

#[cfg(test)]
mod pair_tests {
    use super::*;

    fn table(names: &str, rows: &str) -> String {
        format!("fn f(a: U64, b: U64) -> U64 {{ match ({names}) {{ {rows} }} return 0; }}")
    }

    #[test]
    fn pair_rows_are_disjoint_and_require_a_default() {
        for (names, rows) in [
            ("a,b", "(1,2) => {} (1,2) => {} _ => {}"),
            ("a,b", "(1,2) => {}"),
            ("a,b", "_ => {}"),
            ("a,b", "(1,_) => {} _ => {}"),
            ("a,b", "(1,2) => {} _ => {} (3,4) => {}"),
            ("a,a", "(1,2) => {} _ => {}"),
            ("read(),b", "(1,2) => {} _ => {}"),
            ("a,read()", "(1,2) => {} _ => {}"),
        ] {
            let src = table(names, rows);
            assert!(!parse(&src).diagnostics.is_empty(), "{src}");
            assert!(fix_syntax(&src).is_err(), "{src}");
        }
    }

    #[test]
    fn lowered_rows_have_distinct_expression_ids_and_bounded_depth() {
        let mut rows = String::new();
        for n in 0..32 {
            rows.push_str(&format!("(1,{n}) => {{return {n};}},"));
        }
        let parsed = parse(&table("a,b", &format!("{rows} _ => {{}}, ")));
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let mut seen = std::collections::HashSet::new();
        parsed
            .program
            .visit_exprs(&mut |expr| assert!(seen.insert(expr.id)));
        let extra = table("a,b", &format!("{rows} (1,32) => {{}} _ => {{}}"));
        assert!(parse(&extra)
            .diagnostics
            .iter()
            .any(|d| d.message.contains("32 rows")));
    }
}
