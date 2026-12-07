#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals & identifiers
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),

    // Bindings & types
    Let,
    Var,
    Fn,
    Struct,
    Enum,
    Trait,
    Impl,
    Type,

    // Control flow
    If,
    Else,
    Match,
    For,
    In,
    While,
    Loop,
    Break,
    Continue,
    Return,

    // Modules & visibility
    Pub,
    Use,
    Mod,

    // Concurrency & values
    Spawn,
    Await,
    True,
    False,
    Nil,

    // Operators & punctuation
    Plus,        // +
    Minus,       // -
    Star,        // *
    Slash,       // /
    Percent,     // %
    Eq,          // =
    EqEq,        // ==
    Bang,        // !
    BangEq,      // !=
    Lt,          // <
    LtEq,        // <=
    Gt,          // >
    GtEq,        // >=
    AndAnd,      // &&
    OrOr,        // ||
    Question,    // ?
    Arrow,       // ->
    FatArrow,    // =>
    Colon,       // :
    ColonColon,  // ::
    Semi,        // ;
    Comma,       // ,
    Dot,         // .
    DotDot,      // ..
    LParen,      // (
    RParen,      // )
    LBrace,      // {
    RBrace,      // }
    LBracket,    // [
    RBracket,    // ]

    Newline,
    Eof,
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub lexeme: String,
    pub line: usize,
    pub column: usize,
}

pub struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            column: 1,
        }
    }

    pub fn tokenize(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        loop {
            let tok = self.next_token();
            let is_eof = tok.kind == TokenKind::Eof;
            tokens.push(tok);
            if is_eof {
                break;
            }
        }
        tokens
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_next(&self) -> Option<char> {
        let mut chars = self.src[self.pos..].chars();
        chars.next()?;
        chars.next()
    }

    fn advance(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(ch)
    }

    fn skip_horizontal_whitespace_and_comments(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t' | '\r') => {
                    self.advance();
                }
                Some('/') if self.peek_next() == Some('/') => {
                    while let Some(ch) = self.peek() {
                        if ch == '\n' {
                            break;
                        }
                        self.advance();
                    }
                }
                _ => break,
            }
        }
    }

    pub fn next_token(&mut self) -> Token {
        self.skip_horizontal_whitespace_and_comments();

        let line = self.line;
        let column = self.column;
        let start_pos = self.pos;

        let Some(ch) = self.peek() else {
            return Token {
                kind: TokenKind::Eof,
                lexeme: String::new(),
                line,
                column,
            };
        };

        if ch == '\n' {
            self.advance();
            return Token {
                kind: TokenKind::Newline,
                lexeme: "\n".to_string(),
                line,
                column,
            };
        }

        if ch == '"' {
            return self.read_string(line, column);
        }

        if ch.is_ascii_digit() {
            return self.read_number(line, column);
        }

        if is_ident_start(ch) {
            return self.read_ident_or_keyword(line, column);
        }

        self.advance();
        let kind = match ch {
            '+' => TokenKind::Plus,
            '-' => {
                if self.peek() == Some('>') {
                    self.advance();
                    TokenKind::Arrow
                } else {
                    TokenKind::Minus
                }
            }
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '=' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::EqEq
                } else if self.peek() == Some('>') {
                    self.advance();
                    TokenKind::FatArrow
                } else {
                    TokenKind::Eq
                }
            }
            '!' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::BangEq
                } else {
                    TokenKind::Bang
                }
            }
            '<' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::LtEq
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::GtEq
                } else {
                    TokenKind::Gt
                }
            }
            '&' if self.peek() == Some('&') => {
                self.advance();
                TokenKind::AndAnd
            }
            '|' if self.peek() == Some('|') => {
                self.advance();
                TokenKind::OrOr
            }
            '?' => TokenKind::Question,
            ':' => {
                if self.peek() == Some(':') {
                    self.advance();
                    TokenKind::ColonColon
                } else {
                    TokenKind::Colon
                }
            }
            ';' => TokenKind::Semi,
            ',' => TokenKind::Comma,
            '.' => {
                if self.peek() == Some('.') {
                    self.advance();
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            other => TokenKind::Error(format!("unexpected character '{other}'")),
        };

        let lexeme = self.src[start_pos..self.pos].to_string();
        Token {
            kind,
            lexeme,
            line,
            column,
        }
    }

    fn read_string(&mut self, line: usize, column: usize) -> Token {
        let start_pos = self.pos;
        self.advance();
        let mut value = String::new();
        let mut closed = false;

        while let Some(ch) = self.advance() {
            match ch {
                '"' => {
                    closed = true;
                    break;
                }
                '\\' => match self.advance() {
                    Some('n') => value.push('\n'),
                    Some('r') => value.push('\r'),
                    Some('t') => value.push('\t'),
                    Some('\\') => value.push('\\'),
                    Some('"') => value.push('"'),
                    Some(other) => {
                        return Token {
                            kind: TokenKind::Error(format!("unknown escape '\\{other}'")),
                            lexeme: self.src[start_pos..self.pos].to_string(),
                            line,
                            column,
                        };
                    }
                    None => break,
                },
                other => value.push(other),
            }
        }

        let lexeme = self.src[start_pos..self.pos].to_string();
        if !closed {
            return Token {
                kind: TokenKind::Error("unterminated string literal".to_string()),
                lexeme,
                line,
                column,
            };
        }

        Token {
            kind: TokenKind::Str(value),
            lexeme,
            line,
            column,
        }
    }

    fn read_number(&mut self, line: usize, column: usize) -> Token {
        let start_pos = self.pos;
        let mut is_float = false;

        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() || ch == '_' {
                self.advance();
            } else if ch == '.' && self.peek_next().is_some_and(|c| c.is_ascii_digit()) {
                is_float = true;
                self.advance();
            } else {
                break;
            }
        }

        let lexeme = self.src[start_pos..self.pos].to_string();
        let cleaned: String = lexeme.chars().filter(|&c| c != '_').collect();

        let kind = if is_float {
            match cleaned.parse::<f64>() {
                Ok(n) => TokenKind::Float(n),
                Err(_) => TokenKind::Error(format!("invalid float literal '{lexeme}'")),
            }
        } else {
            match cleaned.parse::<i64>() {
                Ok(n) => TokenKind::Int(n),
                Err(_) => TokenKind::Error(format!("invalid integer literal '{lexeme}'")),
            }
        };

        Token {
            kind,
            lexeme,
            line,
            column,
        }
    }

    fn read_ident_or_keyword(&mut self, line: usize, column: usize) -> Token {
        let start_pos = self.pos;
        while let Some(ch) = self.peek() {
            if is_ident_continue(ch) {
                self.advance();
            } else {
                break;
            }
        }

        let lexeme = self.src[start_pos..self.pos].to_string();
        let kind = match lexeme.as_str() {
            "let" => TokenKind::Let,
            "var" => TokenKind::Var,
            "fn" => TokenKind::Fn,
            "struct" => TokenKind::Struct,
            "enum" => TokenKind::Enum,
            "trait" => TokenKind::Trait,
            "impl" => TokenKind::Impl,
            "type" => TokenKind::Type,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "match" => TokenKind::Match,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "while" => TokenKind::While,
            "loop" => TokenKind::Loop,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "return" => TokenKind::Return,
            "pub" => TokenKind::Pub,
            "use" => TokenKind::Use,
            "mod" => TokenKind::Mod,
            "spawn" => TokenKind::Spawn,
            "await" => TokenKind::Await,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "nil" => TokenKind::Nil,
            _ => TokenKind::Ident(lexeme.clone()),
        };

        Token {
            kind,
            lexeme,
            line,
            column,
        }
    }
}

fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn is_ident_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_path_and_range() {
        let mut lexer = Lexer::new("Status::Ok 0..10");
        let tokens = lexer.tokenize();
        assert_eq!(tokens[0].kind, TokenKind::Ident("Status".into()));
        assert_eq!(tokens[1].kind, TokenKind::ColonColon);
        assert_eq!(tokens[2].kind, TokenKind::Ident("Ok".into()));
        assert_eq!(tokens[3].kind, TokenKind::Int(0));
        assert_eq!(tokens[4].kind, TokenKind::DotDot);
        assert_eq!(tokens[5].kind, TokenKind::Int(10));
    }
}