use aeris_ast::{
    BinaryOp, Block, ElseBranch, EnumDecl, EnumVariant, Expr, FnDecl, Item, MatchArm, Param,
    Pattern, Program, Stmt, StructDecl, StructField, TypeExpr, UnaryOp,
};
use aeris_lexer::{Lexer, Token, TokenKind};

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

pub fn parse(source: &str) -> Result<Program, ParseError> {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize();
    let mut parser = Parser::new(tokens);
    parser.parse_program()
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    pub fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut items = Vec::new();
        self.skip_newlines();

        while !self.is_at_end() {
            items.push(self.parse_item()?);
            self.skip_separators();
        }

        Ok(Program { items })
    }

    fn parse_item(&mut self) -> Result<Item, ParseError> {
        if self.check(&TokenKind::Pub) || self.check(&TokenKind::Fn) {
            Ok(Item::FnDecl(self.parse_fn_decl()?))
        } else if self.check(&TokenKind::Struct) {
            Ok(Item::StructDecl(self.parse_struct_decl()?))
        } else if self.check(&TokenKind::Enum) {
            Ok(Item::EnumDecl(self.parse_enum_decl()?))
        } else {
            Ok(Item::Stmt(self.parse_stmt()?))
        }
    }

    fn parse_struct_decl(&mut self) -> Result<StructDecl, ParseError> {
        self.expect(&TokenKind::Struct, "expected 'struct'")?;
        let name = self.expect_ident("expected struct name")?;
        self.expect(&TokenKind::LBrace, "expected '{' after struct name")?;

        let mut fields = Vec::new();
        self.skip_separators();
        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let field_name = self.expect_ident("expected field name")?;
            self.expect(&TokenKind::Colon, "expected ':' after field name")?;
            let ty = self.parse_type()?;
            fields.push(StructField {
                name: field_name,
                ty,
            });
            self.skip_field_seps();
        }

        self.expect(&TokenKind::RBrace, "expected '}' after struct fields")?;
        Ok(StructDecl { name, fields })
    }

    fn parse_enum_decl(&mut self) -> Result<EnumDecl, ParseError> {
        self.expect(&TokenKind::Enum, "expected 'enum'")?;
        let name = self.expect_ident("expected enum name")?;
        self.expect(&TokenKind::LBrace, "expected '{' after enum name")?;

        let mut variants = Vec::new();
        self.skip_separators();
        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let variant_name = self.expect_ident("expected variant name")?;
            let mut vfields = Vec::new();
            if self.eat(&TokenKind::LParen) {
                self.skip_newlines();
                if !self.check(&TokenKind::RParen) {
                    loop {
                        self.skip_newlines();
                        vfields.push(self.parse_type()?);
                        self.skip_newlines();
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                        self.skip_newlines();
                        if self.check(&TokenKind::RParen) {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RParen, "expected ')' after variant payload types")?;
            }
            variants.push(EnumVariant {
                name: variant_name,
                fields: vfields,
            });
            self.skip_field_seps();
        }

        self.expect(&TokenKind::RBrace, "expected '}' after enum variants")?;
        Ok(EnumDecl { name, variants })
    }

    fn parse_fn_decl(&mut self) -> Result<FnDecl, ParseError> {
        let is_pub = self.eat(&TokenKind::Pub);
        self.expect(&TokenKind::Fn, "expected 'fn'")?;

        let name = self.expect_ident("expected function name")?;
        self.expect(&TokenKind::LParen, "expected '(' after function name")?;

        let mut params = Vec::new();
        self.skip_newlines();
        if !self.check(&TokenKind::RParen) {
            loop {
                self.skip_newlines();
                let param_name = self.expect_ident("expected parameter name")?;
                self.expect(&TokenKind::Colon, "expected ':' after parameter name")?;
                let ty = self.parse_type()?;
                params.push(Param {
                    name: param_name,
                    ty,
                });

                self.skip_newlines();
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                self.skip_newlines();
                if self.check(&TokenKind::RParen) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "expected ')' after parameters")?;

        let return_type = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };

        self.skip_newlines();
        let body = self.parse_block()?;

        Ok(FnDecl {
            is_pub,
            name,
            params,
            return_type,
            body,
        })
    }

    fn parse_type(&mut self) -> Result<TypeExpr, ParseError> {
        let name = self.expect_ident("expected type name")?;
        Ok(TypeExpr::Named(name))
    }

    fn parse_block(&mut self) -> Result<Block, ParseError> {
        self.expect(&TokenKind::LBrace, "expected '{'")?;
        self.skip_newlines();

        let mut stmts = Vec::new();
        let mut tail_expr = None;

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.is_non_expr_stmt_start() {
                stmts.push(self.parse_stmt()?);
                self.skip_separators();
                continue;
            }

            let expr = self.parse_expr()?;

            if self.eat(&TokenKind::Eq) {
                let value = self.parse_expr()?;
                let assign_stmt = match expr {
                    Expr::FieldAccess { target, field } => Stmt::FieldAssign {
                        target: *target,
                        field,
                        value,
                    },
                    Expr::Index { target, index } => Stmt::IndexAssign {
                        target: *target,
                        index: *index,
                        value,
                    },
                    other => {
                        return Err(ParseError {
                            message: format!("invalid assignment target {other:?}"),
                            line: self.current_line(),
                            column: self.current_col(),
                        });
                    }
                };
                stmts.push(assign_stmt);
                self.skip_separators();
                continue;
            }

            let had_sep = self.consume_separators();

            if self.check(&TokenKind::RBrace) && !had_sep {
                tail_expr = Some(Box::new(expr));
                break;
            }

            stmts.push(Stmt::Expr(expr));
            self.skip_newlines();
        }

        self.expect(&TokenKind::RBrace, "expected '}'")?;
        Ok(Block { stmts, tail_expr })
    }

    fn is_non_expr_stmt_start(&self) -> bool {
        if matches!(
            self.peek().map(|t| &t.kind),
            Some(TokenKind::Let)
                | Some(TokenKind::Var)
                | Some(TokenKind::While)
                | Some(TokenKind::For)
                | Some(TokenKind::Break)
                | Some(TokenKind::Continue)
                | Some(TokenKind::Return)
        ) {
            return true;
        }
        if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Ident(_)))
            && matches!(self.tokens.get(self.pos + 1).map(|t| &t.kind), Some(TokenKind::Eq))
        {
            return true;
        }
        false
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        if self.eat(&TokenKind::Let) {
            let name = self.expect_ident("expected variable name after 'let'")?;
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&TokenKind::Eq, "expected '=' in 'let' binding")?;
            let value = self.parse_expr()?;
            Ok(Stmt::Let { name, ty, value })
        } else if self.eat(&TokenKind::Var) {
            let name = self.expect_ident("expected variable name after 'var'")?;
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&TokenKind::Eq, "expected '=' in 'var' binding")?;
            let value = self.parse_expr()?;
            Ok(Stmt::Var { name, ty, value })
        } else if self.eat(&TokenKind::While) {
            let cond = self.parse_expr()?;
            self.skip_newlines();
            let body = self.parse_block()?;
            Ok(Stmt::While { cond, body })
        } else if self.eat(&TokenKind::For) {
            let var = self.expect_ident("expected loop variable after 'for'")?;
            self.expect(&TokenKind::In, "expected 'in' after loop variable")?;
            let iterable = self.parse_expr()?;
            self.skip_newlines();
            let body = self.parse_block()?;
            Ok(Stmt::For {
                var,
                iterable,
                body,
            })
        } else if self.eat(&TokenKind::Break) {
            Ok(Stmt::Break)
        } else if self.eat(&TokenKind::Continue) {
            Ok(Stmt::Continue)
        } else if self.eat(&TokenKind::Return) {
            let val = if self.is_stmt_end() || self.check(&TokenKind::RBrace) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            Ok(Stmt::Return(val))
        } else if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Ident(_)))
            && matches!(self.tokens.get(self.pos + 1).map(|t| &t.kind), Some(TokenKind::Eq))
        {
            let name = self.expect_ident("expected identifier")?;
            self.expect(&TokenKind::Eq, "expected '='")?;
            let value = self.parse_expr()?;
            Ok(Stmt::Assign { name, value })
        } else {
            let expr = self.parse_expr()?;
            if self.eat(&TokenKind::Eq) {
                let value = self.parse_expr()?;
                match expr {
                    Expr::FieldAccess { target, field } => Ok(Stmt::FieldAssign {
                        target: *target,
                        field,
                        value,
                    }),
                    Expr::Index { target, index } => Ok(Stmt::IndexAssign {
                        target: *target,
                        index: *index,
                        value,
                    }),
                    other => Err(ParseError {
                        message: format!("invalid assignment target {other:?}"),
                        line: self.current_line(),
                        column: self.current_col(),
                    }),
                }
            } else {
                Ok(Stmt::Expr(expr))
            }
        }
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.parse_precedence(1)
    }

    fn parse_precedence(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        let mut left = self.parse_unary()?;

        loop {
            if self.check(&TokenKind::DotDot) && min_prec <= 3 {
                self.advance();
                self.skip_newlines();
                let right = self.parse_precedence(4)?;
                left = Expr::Range {
                    start: Box::new(left),
                    end: Box::new(right),
                };
                continue;
            }

            let op_info = self.peek().and_then(|tok| infix_info(&tok.kind));
            let Some((op, prec, next_min_prec)) = op_info else {
                break;
            };
            if prec < min_prec {
                break;
            }

            self.advance();
            self.skip_newlines();
            let right = self.parse_precedence(next_min_prec)?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }

        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        if let Some(tok) = self.peek() {
            match tok.kind {
                TokenKind::Minus => {
                    self.advance();
                    let expr = self.parse_unary()?;
                    return Ok(Expr::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(expr),
                    });
                }
                TokenKind::Bang => {
                    self.advance();
                    let expr = self.parse_unary()?;
                    return Ok(Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    });
                }
                _ => {}
            }
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;

        loop {
            if self.eat(&TokenKind::LParen) {
                let mut args = Vec::new();
                self.skip_newlines();
                if !self.check(&TokenKind::RParen) {
                    loop {
                        self.skip_newlines();
                        args.push(self.parse_expr()?);
                        self.skip_newlines();
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                        self.skip_newlines();
                        if self.check(&TokenKind::RParen) {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RParen, "expected ')' after arguments")?;
                expr = Expr::Call {
                    callee: Box::new(expr),
                    args,
                };
            } else if self.eat(&TokenKind::Dot) {
                let field = self.expect_ident("expected field or method name after '.'")?;
                expr = Expr::FieldAccess {
                    target: Box::new(expr),
                    field,
                };
            } else if self.eat(&TokenKind::LBracket) {
                self.skip_newlines();
                let index = self.parse_expr()?;
                self.skip_newlines();
                self.expect(&TokenKind::RBracket, "expected ']' after index")?;
                expr = Expr::Index {
                    target: Box::new(expr),
                    index: Box::new(index),
                };
            } else {
                break;
            }
        }

        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.advance().ok_or_else(|| ParseError {
            message: "unexpected end of input".to_string(),
            line: 0,
            column: 0,
        })?;

        match tok.kind {
            TokenKind::Int(n) => Ok(Expr::Int(n)),
            TokenKind::Float(n) => Ok(Expr::Float(n)),
            TokenKind::Str(s) => Ok(Expr::Str(s)),
            TokenKind::True => Ok(Expr::Bool(true)),
            TokenKind::False => Ok(Expr::Bool(false)),
            TokenKind::Nil => Ok(Expr::Nil),
            TokenKind::Ident(name) => {
                if self.eat(&TokenKind::ColonColon) {
                    let variant = self.expect_ident("expected variant name after '::'")?;
                    let mut args = Vec::new();
                    if self.eat(&TokenKind::LParen) {
                        self.skip_newlines();
                        if !self.check(&TokenKind::RParen) {
                            loop {
                                self.skip_newlines();
                                args.push(self.parse_expr()?);
                                self.skip_newlines();
                                if !self.eat(&TokenKind::Comma) {
                                    break;
                                }
                                self.skip_newlines();
                                if self.check(&TokenKind::RParen) {
                                    break;
                                }
                            }
                        }
                        self.expect(&TokenKind::RParen, "expected ')' after enum variant arguments")?;
                    }
                    return Ok(Expr::EnumVariant {
                        enum_name: name,
                        variant,
                        args,
                    });
                }

                if self.check(&TokenKind::LBrace) && self.looks_like_struct_init() {
                    self.advance(); // '{'
                    let mut fields = Vec::new();
                    self.skip_separators();
                    while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
                        let fname = self.expect_ident("expected field name in struct literal")?;
                        self.expect(&TokenKind::Colon, "expected ':' after field name")?;
                        let fval = self.parse_expr()?;
                        fields.push((fname, fval));
                        self.skip_field_seps();
                    }
                    self.expect(&TokenKind::RBrace, "expected '}' after struct literal")?;
                    return Ok(Expr::StructInit { name, fields });
                }

                Ok(Expr::Ident(name))
            }
            TokenKind::LBracket => {
                let mut items = Vec::new();
                self.skip_separators();
                while !self.check(&TokenKind::RBracket) && !self.is_at_end() {
                    items.push(self.parse_expr()?);
                    self.skip_field_seps();
                }
                self.expect(&TokenKind::RBracket, "expected ']' after array elements")?;
                Ok(Expr::Array(items))
            }
            TokenKind::LParen => {
                self.skip_newlines();
                let inner = self.parse_expr()?;
                self.skip_newlines();
                self.expect(&TokenKind::RParen, "expected ')' after expression")?;
                Ok(inner)
            }
            TokenKind::If => self.parse_if_expr(),
            TokenKind::Match => self.parse_match_expr(),
            TokenKind::Error(msg) => Err(ParseError {
                message: msg,
                line: tok.line,
                column: tok.column,
            }),
            other => Err(ParseError {
                message: format!("unexpected token {other:?}"),
                line: tok.line,
                column: tok.column,
            }),
        }
    }

    fn looks_like_struct_init(&self) -> bool {
        let mut idx = self.pos + 1;
        while let Some(t) = self.tokens.get(idx) {
            if matches!(t.kind, TokenKind::Newline) {
                idx += 1;
            } else {
                break;
            }
        }
        match self.tokens.get(idx).map(|t| &t.kind) {
            Some(TokenKind::RBrace) => true,
            Some(TokenKind::Ident(_)) => {
                matches!(self.tokens.get(idx + 1).map(|t| &t.kind), Some(TokenKind::Colon))
            }
            _ => false,
        }
    }

    fn parse_if_expr(&mut self) -> Result<Expr, ParseError> {
        let cond = self.parse_expr()?;
        self.skip_newlines();
        let then_branch = self.parse_block()?;

        let else_branch = if self.eat(&TokenKind::Else) {
            self.skip_newlines();
            if self.eat(&TokenKind::If) {
                let elif = self.parse_if_expr()?;
                Some(ElseBranch::If(Box::new(elif)))
            } else {
                Some(ElseBranch::Block(self.parse_block()?))
            }
        } else {
            None
        };

        Ok(Expr::If {
            cond: Box::new(cond),
            then_branch,
            else_branch,
        })
    }

    fn parse_match_expr(&mut self) -> Result<Expr, ParseError> {
        let scrutinee = self.parse_expr()?;
        self.skip_newlines();
        self.expect(&TokenKind::LBrace, "expected '{' after match expression")?;
        self.skip_separators();

        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let pattern = self.parse_pattern()?;
            self.expect(&TokenKind::FatArrow, "expected '=>' in match arm")?;
            let body = self.parse_expr()?;
            arms.push(MatchArm { pattern, body });
            self.skip_field_seps();
        }

        self.expect(&TokenKind::RBrace, "expected '}' after match arms")?;
        Ok(Expr::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        })
    }

    fn parse_pattern(&mut self) -> Result<Pattern, ParseError> {
        let tok = self.advance().ok_or_else(|| ParseError {
            message: "unexpected end of input in pattern".to_string(),
            line: 0,
            column: 0,
        })?;

        match tok.kind {
            TokenKind::Int(n) => Ok(Pattern::Int(n)),
            TokenKind::Str(s) => Ok(Pattern::Str(s)),
            TokenKind::True => Ok(Pattern::Bool(true)),
            TokenKind::False => Ok(Pattern::Bool(false)),
            TokenKind::Ident(name) if name == "_" => Ok(Pattern::Wildcard),
            TokenKind::Ident(name) => {
                if self.eat(&TokenKind::ColonColon) {
                    let variant = self.expect_ident("expected variant name in pattern")?;
                    let mut bindings = Vec::new();
                    if self.eat(&TokenKind::LParen) {
                        self.skip_newlines();
                        if !self.check(&TokenKind::RParen) {
                            loop {
                                self.skip_newlines();
                                bindings.push(self.expect_ident("expected binding name")?);
                                self.skip_newlines();
                                if !self.eat(&TokenKind::Comma) {
                                    break;
                                }
                            }
                        }
                        self.expect(&TokenKind::RParen, "expected ')' after pattern bindings")?;
                    }
                    Ok(Pattern::EnumVariant {
                        enum_name: name,
                        variant,
                        bindings,
                    })
                } else {
                    Ok(Pattern::Ident(name))
                }
            }
            other => Err(ParseError {
                message: format!("unexpected token {other:?} in match pattern"),
                line: tok.line,
                column: tok.column,
            }),
        }
    }

    fn skip_newlines(&mut self) {
        while self.eat(&TokenKind::Newline) {}
    }

    fn skip_field_seps(&mut self) {
        while self.eat(&TokenKind::Comma) || self.eat(&TokenKind::Newline) || self.eat(&TokenKind::Semi) {}
    }

    fn consume_separators(&mut self) -> bool {
        let mut any = false;
        while self.eat(&TokenKind::Newline) || self.eat(&TokenKind::Semi) {
            any = true;
        }
        any
    }

    fn skip_separators(&mut self) {
        let _ = self.consume_separators();
    }

    fn is_stmt_end(&self) -> bool {
        matches!(
            self.peek().map(|t| &t.kind),
            None | Some(TokenKind::Eof) | Some(TokenKind::Newline) | Some(TokenKind::Semi)
        )
    }

    fn is_at_end(&self) -> bool {
        matches!(self.peek().map(|t| &t.kind), None | Some(TokenKind::Eof))
    }

    fn current_line(&self) -> usize {
        self.peek().map(|t| t.line).unwrap_or(0)
    }

    fn current_col(&self) -> usize {
        self.peek().map(|t| t.column).unwrap_or(0)
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn check(&self, kind: &TokenKind) -> bool {
        self.peek().is_some_and(|t| &t.kind == kind)
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, msg: &str) -> Result<Token, ParseError> {
        if let Some(tok) = self.peek() {
            if &tok.kind == kind {
                return Ok(self.advance().unwrap());
            }
            return Err(ParseError {
                message: format!("{msg}, found {:?}", tok.kind),
                line: tok.line,
                column: tok.column,
            });
        }
        Err(ParseError {
            message: format!("{msg}, found end of input"),
            line: 0,
            column: 0,
        })
    }

    fn expect_ident(&mut self, msg: &str) -> Result<String, ParseError> {
        if let Some(tok) = self.peek() {
            if let TokenKind::Ident(name) = tok.kind.clone() {
                self.advance();
                return Ok(name);
            }
            return Err(ParseError {
                message: format!("{msg}, found {:?}", tok.kind),
                line: tok.line,
                column: tok.column,
            });
        }
        Err(ParseError {
            message: format!("{msg}, found end of input"),
            line: 0,
            column: 0,
        })
    }
}

fn infix_info(kind: &TokenKind) -> Option<(BinaryOp, u8, u8)> {
    match kind {
        TokenKind::OrOr => Some((BinaryOp::OrOr, 1, 2)),
        TokenKind::AndAnd => Some((BinaryOp::AndAnd, 2, 3)),
        TokenKind::EqEq => Some((BinaryOp::EqEq, 3, 4)),
        TokenKind::BangEq => Some((BinaryOp::BangEq, 3, 4)),
        TokenKind::Lt => Some((BinaryOp::Lt, 4, 5)),
        TokenKind::LtEq => Some((BinaryOp::LtEq, 4, 5)),
        TokenKind::Gt => Some((BinaryOp::Gt, 4, 5)),
        TokenKind::GtEq => Some((BinaryOp::GtEq, 4, 5)),
        TokenKind::Plus => Some((BinaryOp::Add, 5, 6)),
        TokenKind::Minus => Some((BinaryOp::Sub, 5, 6)),
        TokenKind::Star => Some((BinaryOp::Mul, 6, 7)),
        TokenKind::Slash => Some((BinaryOp::Div, 6, 7)),
        TokenKind::Percent => Some((BinaryOp::Mod, 6, 7)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_struct_enum_and_match() {
        let src = r#"
struct Point { x: Int, y: Int }
enum Msg { Ping, Text(String) }

let p = Point { x: 3, y: 4 }
let m = Msg::Text("hi")
match m {
    Msg::Ping => 0,
    Msg::Text(t) => len(t),
}
"#;
        let prog = parse(src).expect("should parse");
        assert_eq!(prog.items.len(), 5);
    }
}