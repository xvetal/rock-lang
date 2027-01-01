use std::{fmt, iter::Peekable, str::Chars};

// The lexer, parser, checker and compiler handle nesting recursively, so it is
// limited.
pub const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Int(u64),
    Float(f64),
    Str(String),
    // A string with `{expr}` in it.
    Interp(Vec<Piece>),
    Char(char),
    Ident(String),
    Let,
    Const,
    Mut,
    True,
    False,
    If,
    Else,
    While,
    Loop,
    For,
    In,
    Fn,
    Struct,
    Enum,
    Impl,
    Trait,
    Use,
    Pub,
    Match,
    SelfValue,
    SelfType,
    Return,
    Break,
    Continue,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Caret,
    Tilde,
    // `>>` is two of `>`, as it also ends `Option<Option<int>>`.
    Shl,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Eq,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Bang,
    AndAnd,
    Amp,
    OrOr,
    Pipe,
    At,
    Question,
    Semicolon,
    Comma,
    Colon,
    ColonColon,
    // `:8.2` before the `}` of `{x:8.2}` in a string.
    Format(Format),
    Arrow,
    FatArrow,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Dot,
    DotDot,
    DotDotEq,
    Eof,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Token::Int(n) => write!(f, "{n}"),
            Token::Float(x) => write_float(f, *x),
            Token::Str(s) => write!(f, "{}", quote(s)),
            Token::Interp(pieces) => {
                write!(f, "\"")?;
                for piece in pieces {
                    match piece {
                        Piece::Text(s) => write!(f, "{}", escape(s))?,
                        Piece::Code(tokens) => {
                            let code: Vec<String> = (tokens.iter())
                                .filter(|t| t.token != Token::Eof)
                                .map(|t| t.token.to_string())
                                .collect();
                            write!(f, "{{{}", code.join(" "))?;
                        }
                    }
                }
                write!(f, "\"")
            }
            Token::Format(format) => write!(f, "{format}"),
            Token::Char(c) => write!(f, "{c:?}"),
            Token::Ident(name) => write!(f, "{name}"),
            Token::Let => write!(f, "let"),
            Token::Const => write!(f, "const"),
            Token::Mut => write!(f, "mut"),
            Token::True => write!(f, "true"),
            Token::False => write!(f, "false"),
            Token::If => write!(f, "if"),
            Token::Else => write!(f, "else"),
            Token::While => write!(f, "while"),
            Token::Loop => write!(f, "loop"),
            Token::For => write!(f, "for"),
            Token::In => write!(f, "in"),
            Token::Fn => write!(f, "fn"),
            Token::Struct => write!(f, "struct"),
            Token::Enum => write!(f, "enum"),
            Token::Impl => write!(f, "impl"),
            Token::Trait => write!(f, "trait"),
            Token::Use => write!(f, "use"),
            Token::Pub => write!(f, "pub"),
            Token::Match => write!(f, "match"),
            Token::SelfValue => write!(f, "self"),
            Token::SelfType => write!(f, "Self"),
            Token::Return => write!(f, "return"),
            Token::Break => write!(f, "break"),
            Token::Continue => write!(f, "continue"),
            Token::Plus => write!(f, "+"),
            Token::Minus => write!(f, "-"),
            Token::Star => write!(f, "*"),
            Token::Slash => write!(f, "/"),
            Token::Percent => write!(f, "%"),
            Token::PlusEq => write!(f, "+="),
            Token::MinusEq => write!(f, "-="),
            Token::StarEq => write!(f, "*="),
            Token::SlashEq => write!(f, "/="),
            Token::PercentEq => write!(f, "%="),
            Token::Caret => write!(f, "^"),
            Token::Tilde => write!(f, "~"),
            Token::Shl => write!(f, "<<"),
            Token::AmpEq => write!(f, "&="),
            Token::PipeEq => write!(f, "|="),
            Token::CaretEq => write!(f, "^="),
            Token::ShlEq => write!(f, "<<="),
            Token::ShrEq => write!(f, ">>="),
            Token::Eq => write!(f, "="),
            Token::EqEq => write!(f, "=="),
            Token::NotEq => write!(f, "!="),
            Token::Lt => write!(f, "<"),
            Token::LtEq => write!(f, "<="),
            Token::Gt => write!(f, ">"),
            Token::GtEq => write!(f, ">="),
            Token::Bang => write!(f, "!"),
            Token::AndAnd => write!(f, "&&"),
            Token::Amp => write!(f, "&"),
            Token::OrOr => write!(f, "||"),
            Token::Pipe => write!(f, "|"),
            Token::At => write!(f, "@"),
            Token::Question => write!(f, "?"),
            Token::Semicolon => write!(f, ";"),
            Token::Comma => write!(f, ","),
            Token::Colon => write!(f, ":"),
            Token::ColonColon => write!(f, "::"),
            Token::Arrow => write!(f, "->"),
            Token::FatArrow => write!(f, "=>"),
            Token::LParen => write!(f, "("),
            Token::RParen => write!(f, ")"),
            Token::LBrace => write!(f, "{{"),
            Token::RBrace => write!(f, "}}"),
            Token::LBracket => write!(f, "["),
            Token::RBracket => write!(f, "]"),
            Token::Dot => write!(f, "."),
            Token::DotDot => write!(f, ".."),
            Token::DotDotEq => write!(f, "..="),
            Token::Eof => write!(f, "end of input"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    // The place of the file among those of the program. Messages show a
    // position without it.
    pub file: usize,
    pub line: usize,
    pub col: usize,
}

// The files of the standard library have numbers from here on.
pub const LIBRARY: usize = 1 << (usize::BITS - 1);

impl Pos {
    pub fn in_library(self) -> bool {
        self.file >= LIBRARY
    }

    fn advance(&mut self, c: char) {
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
    }
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

// How `{x:<8.2}` in a string writes `x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Format {
    pub fill: Option<Fill>,
    // At least this many characters, or any number for 0.
    pub width: usize,
    // How many digits a float has after the dot.
    pub decimals: Option<usize>,
    // Whether a float has a power of 10, for an `e` at the end.
    pub exponent: bool,
    // Another letter at the end, for an int.
    pub base: Option<Base>,
}

// The base in which an int is written, after `-` if it is negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Base {
    Binary,
    Octal,
    Hex,
    // With the digits `A` to `F`.
    UpperHex,
}

impl Base {
    fn of(letter: char) -> Option<Self> {
        match letter {
            'b' => Some(Base::Binary),
            'o' => Some(Base::Octal),
            'x' => Some(Base::Hex),
            'X' => Some(Base::UpperHex),
            _ => None,
        }
    }
}

impl fmt::Display for Base {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Base::Binary => "b",
            Base::Octal => "o",
            Base::Hex => "x",
            Base::UpperHex => "X",
        })
    }
}

pub const NOT_A_FORMAT: &str = "expected a format such as '8', '<8', '08', '.2' or 'x' after ':'";

// What fills the width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    // `<`, which has spaces after the value.
    After,
    // `>`, which has them before it.
    Before,
    // `0`, which has zeros between the sign and the digits.
    Zeros,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let fill = match self.fill {
            Some(Fill::After) => "<",
            Some(Fill::Before) => ">",
            Some(Fill::Zeros) => "0",
            None => "",
        };
        write!(f, ":{fill}")?;
        if self.width > 0 {
            write!(f, "{}", self.width)?;
        }
        if let Some(n) = self.decimals {
            write!(f, ".{n}")?;
        }
        if self.exponent {
            f.write_str("e")?;
        }
        match self.base {
            Some(base) => write!(f, "{base}"),
            None => Ok(()),
        }
    }
}

// A part of an interpolated string. The tokens of `{expr}` are those of
// `expr` followed by its closing `}`, so that the parser can tell
// `"{a b}"` from `"{a}"`.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Code(Vec<Located>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    pub token: Token,
    pub pos: Pos,
}

pub fn tokenize(input: &str) -> Result<Vec<Located>, String> {
    tokenize_file(input, 0)
}

pub fn tokenize_file(input: &str, file: usize) -> Result<Vec<Located>, String> {
    let mut chars = input.chars().peekable();
    let mut pos = Pos {
        file,
        line: 1,
        col: 1,
    };
    lex(&mut chars, &mut pos, None, 0)
}

// Reads tokens up to the end of the input or, in the `{expr}` of a string
// that starts at `string`, up to the `}` that closes it. `depth` counts the
// strings around it.
fn lex(
    chars: &mut Peekable<Chars>,
    pos: &mut Pos,
    string: Option<Pos>,
    depth: usize,
) -> Result<Vec<Located>, String> {
    let mut tokens = Vec::new();
    let mut end = *pos;
    let mut braces = 0;

    while let Some(c) = chars.next() {
        let start = *pos;
        pos.advance(c);
        let token = match c {
            _ if c.is_whitespace() => continue,
            '+' if eat(chars, pos, '=') => Token::PlusEq,
            '+' => Token::Plus,
            '-' if eat(chars, pos, '>') => Token::Arrow,
            '-' if eat(chars, pos, '=') => Token::MinusEq,
            '-' => Token::Minus,
            '*' if eat(chars, pos, '=') => Token::StarEq,
            '*' => Token::Star,
            '/' if eat(chars, pos, '/') => {
                while let Some(c) = chars.next_if(|&c| c != '\n') {
                    pos.advance(c);
                }
                continue;
            }
            '/' if eat(chars, pos, '*') => {
                block_comment(chars, pos, start)?;
                continue;
            }
            '/' if eat(chars, pos, '=') => Token::SlashEq,
            '/' => Token::Slash,
            '%' if eat(chars, pos, '=') => Token::PercentEq,
            '%' => Token::Percent,
            '=' if eat(chars, pos, '=') => Token::EqEq,
            '=' if eat(chars, pos, '>') => Token::FatArrow,
            '=' => Token::Eq,
            '!' if eat(chars, pos, '=') => Token::NotEq,
            '!' => Token::Bang,
            '&' if eat(chars, pos, '&') => Token::AndAnd,
            '&' if eat(chars, pos, '=') => Token::AmpEq,
            '&' => Token::Amp,
            '|' if eat(chars, pos, '|') => Token::OrOr,
            '|' if eat(chars, pos, '=') => Token::PipeEq,
            '|' => Token::Pipe,
            '^' if eat(chars, pos, '=') => Token::CaretEq,
            '^' => Token::Caret,
            '~' => Token::Tilde,
            '@' => Token::At,
            '?' => Token::Question,
            '<' if eat(chars, pos, '<') => {
                if eat(chars, pos, '=') {
                    Token::ShlEq
                } else {
                    Token::Shl
                }
            }
            '<' if eat(chars, pos, '=') => Token::LtEq,
            '<' => Token::Lt,
            '>' if eat(chars, pos, '=') => Token::GtEq,
            '>' if chars.clone().take(2).eq(['>', '=']) => {
                eat(chars, pos, '>');
                eat(chars, pos, '=');
                Token::ShrEq
            }
            '>' => Token::Gt,
            ';' => Token::Semicolon,
            ',' => Token::Comma,
            ':' if eat(chars, pos, ':') => Token::ColonColon,
            ':' if braces == 0 && string.is_some() => match format_text(chars) {
                Some(text) => {
                    for c in text.chars() {
                        eat(chars, pos, c);
                    }
                    Token::Format(format(&text, start)?)
                }
                // The parser would not see these, as they make no tokens.
                None if ["#", "0x}", "0o}", "0b}", "0e}"]
                    .iter()
                    .any(|start| chars.clone().take(start.len()).eq(start.chars())) =>
                {
                    return Err(format!("{start}: {NOT_A_FORMAT}"));
                }
                None => Token::Colon,
            },
            ':' => Token::Colon,
            '(' => Token::LParen,
            ')' => Token::RParen,
            '{' => {
                braces += 1;
                Token::LBrace
            }
            '}' if braces == 0 && string.is_some() => {
                tokens.push(Located {
                    token: Token::RBrace,
                    pos: start,
                });
                tokens.push(Located {
                    token: Token::Eof,
                    pos: start,
                });
                return Ok(tokens);
            }
            '}' => {
                braces -= 1;
                Token::RBrace
            }
            '[' => Token::LBracket,
            ']' => Token::RBracket,
            '.' if eat(chars, pos, '.') => {
                if eat(chars, pos, '=') {
                    Token::DotDotEq
                } else {
                    Token::DotDot
                }
            }
            '.' => Token::Dot,
            '"' => self::string(chars, pos, start, depth)?,
            '`' => Token::Str(raw_string(chars, pos, start)?),
            '\'' => Token::Char(char_literal(chars, pos, start)?),
            '0'..='9' => {
                let mut text = String::from(c);
                // In `t.0.1` the numbers are the places of items in tuples,
                // which have only digits.
                let after_dot = tokens.last().is_some_and(|t| t.token == Token::Dot);
                let radix = match chars.peek() {
                    _ if c != '0' || after_dot => 10,
                    Some('x') => 16,
                    Some('o') => 8,
                    Some('b') => 2,
                    _ => 10,
                };
                if after_dot {
                    while let Some(d) = chars.next_if(char::is_ascii_digit) {
                        pos.advance(d);
                        text.push(d);
                    }
                } else if radix == 10 {
                    digits(chars, pos, radix, &mut text)?;
                } else {
                    text = prefixed_digits(chars, pos, radix)?;
                }
                let decimal = !after_dot && radix == 10;
                let has_fraction = decimal && fraction_follows(chars);
                if has_fraction {
                    eat(chars, pos, '.');
                    text.push('.');
                    digits(chars, pos, 10, &mut text)?;
                }
                let has_exponent = decimal && exponent_follows(chars);
                if has_exponent {
                    text += &exponent(chars, pos)?;
                }
                if has_fraction || has_exponent {
                    let value: f64 = text.parse().expect("these digits are of a float");
                    if value.is_infinite() {
                        return Err(format!("{start}: float literal is too large"));
                    }
                    Token::Float(value)
                } else {
                    let value = u64::from_str_radix(&text, radix);
                    Token::Int(value.map_err(|_| format!("{start}: integer literal is too large"))?)
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut name = String::from(c);
                while let Some(&d) = chars.peek() {
                    if !(d.is_ascii_alphanumeric() || d == '_') {
                        break;
                    }
                    name.push(d);
                    chars.next();
                    pos.advance(d);
                }
                match name.as_str() {
                    "let" => Token::Let,
                    "const" => Token::Const,
                    "mut" => Token::Mut,
                    "true" => Token::True,
                    "false" => Token::False,
                    "if" => Token::If,
                    "else" => Token::Else,
                    "while" => Token::While,
                    "loop" => Token::Loop,
                    "for" => Token::For,
                    "in" => Token::In,
                    "fn" => Token::Fn,
                    "struct" => Token::Struct,
                    "enum" => Token::Enum,
                    "impl" => Token::Impl,
                    "trait" => Token::Trait,
                    "use" => Token::Use,
                    "pub" => Token::Pub,
                    "match" => Token::Match,
                    "self" => Token::SelfValue,
                    "Self" => Token::SelfType,
                    "return" => Token::Return,
                    "break" => Token::Break,
                    "continue" => Token::Continue,
                    _ => Token::Ident(name),
                }
            }
            _ => return Err(format!("{start}: unexpected character: '{c}'")),
        };

        tokens.push(Located { token, pos: start });
        end = *pos;
    }

    if let Some(string) = string {
        return Err(format!("{string}: unterminated string"));
    }
    tokens.push(Located {
        token: Token::Eof,
        pos: end,
    });
    Ok(tokens)
}

// Adds the next digits to `text`, without each `_` between two of them.
fn digits(
    chars: &mut Peekable<Chars>,
    pos: &mut Pos,
    radix: u32,
    text: &mut String,
) -> Result<(), String> {
    while let Some(d) = chars.next_if(|&c| c.is_digit(radix) || c == '_') {
        if d != '_' {
            text.push(d);
        } else if text.is_empty() || !chars.peek().is_some_and(|&c| is_digit_like(c, radix)) {
            return Err(format!("{pos}: '_' in a number must be between digits"));
        }
        pos.advance(d);
    }
    Ok(())
}

// Whether `c` is a digit or, after `0x`, `0o` or `0b`, is read as a wrong one.
fn is_digit_like(c: char, radix: u32) -> bool {
    c.is_ascii_digit() || radix != 10 && c.is_ascii_alphabetic()
}

// The digits after `0`, where the letter of the radix is next.
fn prefixed_digits(
    chars: &mut Peekable<Chars>,
    pos: &mut Pos,
    radix: u32,
) -> Result<String, String> {
    let (letter, name) = match radix {
        2 => ('b', "a binary"),
        8 => ('o', "an octal"),
        _ => ('x', "a hexadecimal"),
    };
    eat(chars, pos, letter);
    let mut text = String::new();
    digits(chars, pos, radix, &mut text)?;
    match chars.peek() {
        Some(&c) if is_digit_like(c, radix) => {
            Err(format!("{pos}: invalid digit '{c}' in {name} number"))
        }
        _ if text.is_empty() => Err(format!("{pos}: expected digits after '0{letter}'")),
        _ => Ok(text),
    }
}

// The format that comes next if it is all that is left before `}`. It is read
// at once, as `5.10` would be the number 5.1.
fn format_text(chars: &Peekable<Chars>) -> Option<String> {
    let text: String = chars.clone().take_while(|&c| c != '}').collect();
    let number = text.strip_suffix(|c| c == 'e' || Base::of(c).is_some());
    let filled = number.unwrap_or(&text);
    let size = filled.strip_prefix(['<', '>', '0']);
    let (width, decimals) = match size.unwrap_or(filled).split_once('.') {
        Some((width, decimals)) => (width, Some(decimals)),
        None => (size.unwrap_or(filled), None),
    };
    let is_number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let has_width = is_number(width) && !width.starts_with('0');
    let fits = match decimals {
        Some(decimals) => {
            (number.is_none() || text.ends_with('e'))
                && is_number(decimals)
                && (has_width || width.is_empty() && size.is_none())
        }
        None => has_width || number == Some(""),
    };
    fits.then_some(text)
}

// The format of `text`, which `format_text` gave.
fn format(text: &str, pos: Pos) -> Result<Format, String> {
    let base = text.chars().last().and_then(Base::of);
    let exponent = text.ends_with('e');
    let text = if base.is_some() || exponent {
        &text[..text.len() - 1]
    } else {
        text
    };
    let fill = match text.chars().next() {
        Some('<') => Some(Fill::After),
        Some('>') => Some(Fill::Before),
        Some('0') => Some(Fill::Zeros),
        _ => None,
    };
    let size = if fill.is_some() { &text[1..] } else { text };
    let (width, decimals) = size.split_once('.').unwrap_or((size, ""));
    let number = |digits: &str| match digits.parse() {
        Ok(n) if n <= 100 => Ok(n),
        _ => Err(format!(
            "{pos}: a width or a number of digits can be at most 100"
        )),
    };
    let some = |digits: &str| (!digits.is_empty()).then(|| number(digits)).transpose();
    Ok(Format {
        fill,
        width: some(width)?.unwrap_or(0),
        decimals: some(decimals)?,
        exponent,
        base,
    })
}

// Whether a dot and a digit come next, unlike in `1..2` and `1.to_str()`.
fn fraction_follows(chars: &Peekable<Chars>) -> bool {
    let mut ahead = chars.clone();
    ahead.next() == Some('.') && ahead.next().is_some_and(|c| c.is_ascii_digit())
}

// Whether an `e` comes next that does not start a word, as `1else` has.
fn exponent_follows(chars: &Peekable<Chars>) -> bool {
    let mut ahead = chars.clone();
    ahead.next() == Some('e') && !ahead.next().is_some_and(|c| c.is_ascii_alphabetic())
}

// The `e` that comes next, with the sign and the digits after it.
fn exponent(chars: &mut Peekable<Chars>, pos: &mut Pos) -> Result<String, String> {
    eat(chars, pos, 'e');
    let sign = if eat(chars, pos, '-') {
        "-"
    } else {
        eat(chars, pos, '+');
        ""
    };
    let mut text = String::new();
    digits(chars, pos, 10, &mut text)?;
    if text.is_empty() {
        return Err(format!("{pos}: expected digits after 'e'"));
    }
    Ok(format!("e{sign}{text}"))
}

// Writes a string as a literal.
pub fn quote(s: &str) -> String {
    format!("\"{}\"", escape(s))
}

// `s` as it is written between quotes. A `{` of `s` gets a `\`, unlike the one
// in an escape such as `\u{1b}`.
fn escape(s: &str) -> String {
    let parts = s.split('{').map(|part| {
        let quoted = format!("{part:?}");
        quoted[1..quoted.len() - 1].to_string()
    });
    parts.collect::<Vec<_>>().join("\\{")
}

// Writes a float as a literal, which always has a dot.
pub fn write_float(f: &mut fmt::Formatter, x: f64) -> fmt::Result {
    let text = x.to_string();
    let dot = if text.contains('.') { "" } else { ".0" };
    write!(f, "{text}{dot}")
}

// Skips a comment after its `/*`. Comments nest, so `/* a /* b */ c */`
// is one comment, and one can be put around code that has them.
fn block_comment(chars: &mut Peekable<Chars>, pos: &mut Pos, start: Pos) -> Result<(), String> {
    let mut depth = 1;
    while depth > 0 {
        let Some(c) = chars.next() else {
            return Err(format!("{start}: unterminated comment"));
        };
        pos.advance(c);
        if c == '/' && eat(chars, pos, '*') {
            depth += 1;
        } else if c == '*' && eat(chars, pos, '/') {
            depth -= 1;
        }
    }
    Ok(())
}

// A string without `{` is a plain `Str`.
fn string(
    chars: &mut Peekable<Chars>,
    pos: &mut Pos,
    start: Pos,
    depth: usize,
) -> Result<Token, String> {
    if depth == MAX_DEPTH {
        return Err(format!(
            "{start}: nesting is too deep, the limit is {MAX_DEPTH}"
        ));
    }
    let mut pieces = Vec::new();
    let mut text = String::new();
    loop {
        if eat(chars, pos, '{') {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
            pieces.push(Piece::Code(lex(chars, pos, Some(start), depth + 1)?));
            continue;
        }
        let Some(c) = quoted(chars, pos, '"', start, "string")? else {
            break;
        };
        text.push(c);
    }
    if pieces.is_empty() {
        return Ok(Token::Str(text));
    }
    pieces.push(Piece::Text(text));
    pieces.retain(|piece| *piece != Piece::Text(String::new()));
    Ok(Token::Interp(pieces))
}

// A string between backticks, where every character is itself.
fn raw_string(chars: &mut Peekable<Chars>, pos: &mut Pos, start: Pos) -> Result<String, String> {
    let mut text = String::new();
    loop {
        let c = (chars.next()).ok_or_else(|| format!("{start}: unterminated string"))?;
        pos.advance(c);
        if c == '`' {
            return Ok(text);
        }
        text.push(c);
    }
}

fn char_literal(chars: &mut Peekable<Chars>, pos: &mut Pos, start: Pos) -> Result<char, String> {
    let what = "char literal";
    let Some(c) = quoted(chars, pos, '\'', start, what)? else {
        return Err(format!("{start}: empty char literal"));
    };
    if eat(chars, pos, '\'') {
        return Ok(c);
    }
    // `'ab'` holds too many characters, but `'a` on its own is not closed.
    if chars.take_while(|&c| c != '\n').any(|c| c == '\'') {
        Err(format!("{start}: a char literal holds one character"))
    } else {
        Err(format!("{start}: unterminated {what}"))
    }
}

// The next character of a string or a char literal that starts at `start`,
// with escapes such as `\n` replaced, or `None` at the `close` quote.
fn quoted(
    chars: &mut Peekable<Chars>,
    pos: &mut Pos,
    close: char,
    start: Pos,
    what: &str,
) -> Result<Option<char>, String> {
    let unterminated = || format!("{start}: unterminated {what}");
    let at = *pos;
    let c = chars.next().ok_or_else(unterminated)?;
    pos.advance(c);
    if c == close {
        return Ok(None);
    }
    if c != '\\' {
        return Ok(Some(c));
    }
    let escaped = chars.next().ok_or_else(unterminated)?;
    pos.advance(escaped);
    Ok(Some(match escaped {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        'u' => unicode(chars, pos, at)?,
        '\\' => '\\',
        '"' => '"',
        '\'' => '\'',
        '{' if close == '"' => '{',
        _ => return Err(format!("{at}: unknown escape: \\{escaped}")),
    }))
}

// The character of an escape such as `\u{1f600}`, which starts at `at`, after
// its `\u`.
fn unicode(chars: &mut Peekable<Chars>, pos: &mut Pos, at: Pos) -> Result<char, String> {
    if !eat(chars, pos, '{') {
        return Err(format!("{at}: expected '{{' after '\\u'"));
    }
    let mut digits = String::new();
    while let Some(d) = chars.next_if(|c| c.is_ascii_hexdigit()) {
        pos.advance(d);
        digits.push(d);
    }
    if !(1..=6).contains(&digits.len()) || !eat(chars, pos, '}') {
        return Err(format!(
            "{at}: expected 1 to 6 hex digits and '}}' after '\\u{{'"
        ));
    }
    let code = u32::from_str_radix(&digits, 16).unwrap();
    char::from_u32(code).ok_or_else(|| format!("{at}: no character has the code 0x{code:x}"))
}

fn eat(chars: &mut Peekable<Chars>, pos: &mut Pos, expected: char) -> bool {
    let matched = chars.next_if_eq(&expected).is_some();
    if matched {
        pos.advance(expected);
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(input: &str) -> Result<Vec<Token>, String> {
        tokenize(input).map(|tokens| tokens.into_iter().map(|t| t.token).collect())
    }

    fn ident(name: &str) -> Token {
        Token::Ident(name.to_string())
    }

    #[test]
    fn single_char_tokens() {
        assert_eq!(
            tokens("+-*/%(){}"),
            Ok(vec![
                Token::Plus,
                Token::Minus,
                Token::Star,
                Token::Slash,
                Token::Percent,
                Token::LParen,
                Token::RParen,
                Token::LBrace,
                Token::RBrace,
                Token::Eof
            ])
        );
    }

    #[test]
    fn integers() {
        assert_eq!(
            tokens("0 42 123"),
            Ok(vec![
                Token::Int(0),
                Token::Int(42),
                Token::Int(123),
                Token::Eof
            ])
        );
    }

    #[test]
    fn expression() {
        assert_eq!(
            tokens("12 + (3*4)"),
            Ok(vec![
                Token::Int(12),
                Token::Plus,
                Token::LParen,
                Token::Int(3),
                Token::Star,
                Token::Int(4),
                Token::RParen,
                Token::Eof
            ])
        );
    }

    #[test]
    fn numbers_with_underscores_and_other_bases() {
        for (code, value) in [
            ("1_000_000", 1_000_000),
            ("0_7", 7),
            ("0xff", 255),
            ("0xFf_0a", 0xff0a),
            ("0b1010_0101", 165),
            ("0o755", 493),
            ("0x0", 0),
            ("0xffffffffffffffff", u64::MAX),
        ] {
            assert_eq!(tokens(code), Ok(vec![Token::Int(value), Token::Eof]));
        }
        assert_eq!(
            tokens("1_0.2_5 0xe..0b1 0x1.f t.0.1"),
            Ok(vec![
                Token::Float(10.25),
                Token::Int(14),
                Token::DotDot,
                Token::Int(1),
                Token::Int(1),
                Token::Dot,
                ident("f"),
                ident("t"),
                Token::Dot,
                Token::Int(0),
                Token::Dot,
                Token::Int(1),
                Token::Eof
            ])
        );
        // The place of an item in a tuple has only digits.
        assert_eq!(
            tokens("t.0x1 t.1_0"),
            Ok(vec![
                ident("t"),
                Token::Dot,
                Token::Int(0),
                ident("x1"),
                ident("t"),
                Token::Dot,
                Token::Int(1),
                ident("_0"),
                Token::Eof
            ])
        );
        for (code, error) in [
            ("1_", "1:2: '_' in a number must be between digits"),
            ("1__0", "1:2: '_' in a number must be between digits"),
            ("1_a", "1:2: '_' in a number must be between digits"),
            ("1_.5", "1:2: '_' in a number must be between digits"),
            ("1.5_", "1:4: '_' in a number must be between digits"),
            ("0x_ff", "1:3: '_' in a number must be between digits"),
            ("0xf_", "1:4: '_' in a number must be between digits"),
            ("0x", "1:3: expected digits after '0x'"),
            ("0b;", "1:3: expected digits after '0b'"),
            ("0b102", "1:5: invalid digit '2' in a binary number"),
            ("0b1_2", "1:5: invalid digit '2' in a binary number"),
            ("0o8", "1:3: invalid digit '8' in an octal number"),
            ("0xfg", "1:4: invalid digit 'g' in a hexadecimal number"),
            ("0x1ffffffffffffffff", "1:1: integer literal is too large"),
        ] {
            assert_eq!(tokens(code), Err(error.to_string()), "{code}");
        }
    }

    #[test]
    fn number_followed_by_operator() {
        assert_eq!(
            tokens("123+"),
            Ok(vec![Token::Int(123), Token::Plus, Token::Eof])
        );
    }

    #[test]
    fn skips_whitespace() {
        assert_eq!(tokens(" \t\r\n42 "), Ok(vec![Token::Int(42), Token::Eof]));
    }

    #[test]
    fn skips_comments() {
        assert_eq!(
            tokens("1 // one\n+ 2 /// two"),
            Ok(vec![Token::Int(1), Token::Plus, Token::Int(2), Token::Eof])
        );
        assert_eq!(tokens("// only a comment\n"), Ok(vec![Token::Eof]));
        assert_eq!(
            tokens("1 / 2 // 3"),
            Ok(vec![Token::Int(1), Token::Slash, Token::Int(2), Token::Eof])
        );
    }

    #[test]
    fn skips_block_comments() {
        assert_eq!(
            tokens("1 /* one\n two */ + /**/ 2 /* a /* b */ c */ * 3 /*/ x */"),
            Ok(vec![
                Token::Int(1),
                Token::Plus,
                Token::Int(2),
                Token::Star,
                Token::Int(3),
                Token::Eof
            ])
        );
        assert_eq!(
            tokens("1 /***/ / 2"),
            Ok(vec![Token::Int(1), Token::Slash, Token::Int(2), Token::Eof])
        );
        let positions: Vec<String> = tokenize("/* x\n y */ 1")
            .unwrap()
            .iter()
            .map(|t| t.pos.to_string())
            .collect();
        assert_eq!(positions, ["2:7", "2:8"]);
    }

    #[test]
    fn comment_may_hold_any_character() {
        assert_eq!(
            tokens("// привет & | . \"\n1"),
            Ok(vec![Token::Int(1), Token::Eof])
        );
    }

    #[test]
    fn empty_input() {
        assert_eq!(tokens(""), Ok(vec![Token::Eof]));
    }

    #[test]
    fn max_u64() {
        assert_eq!(
            tokens("18446744073709551615"),
            Ok(vec![Token::Int(u64::MAX), Token::Eof])
        );
    }

    #[test]
    fn identifiers() {
        assert_eq!(
            tokens("x foo_bar _tmp x1"),
            Ok(vec![
                ident("x"),
                ident("foo_bar"),
                ident("_tmp"),
                ident("x1"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn let_keyword() {
        assert_eq!(tokens("let"), Ok(vec![Token::Let, Token::Eof]));
        assert_eq!(tokens("const"), Ok(vec![Token::Const, Token::Eof]));
        assert_eq!(tokens("mut"), Ok(vec![Token::Mut, Token::Eof]));
    }

    #[test]
    fn bool_keywords() {
        assert_eq!(
            tokens("true false truth"),
            Ok(vec![Token::True, Token::False, ident("truth"), Token::Eof])
        );
    }

    #[test]
    fn if_else_keywords() {
        assert_eq!(
            tokens("if else iffy"),
            Ok(vec![Token::If, Token::Else, ident("iffy"), Token::Eof])
        );
    }

    #[test]
    fn while_keyword() {
        assert_eq!(tokens("while"), Ok(vec![Token::While, Token::Eof]));
        assert_eq!(tokens("loop"), Ok(vec![Token::Loop, Token::Eof]));
    }

    #[test]
    fn for_keywords() {
        assert_eq!(
            tokens("for in index"),
            Ok(vec![Token::For, Token::In, ident("index"), Token::Eof])
        );
    }

    #[test]
    fn fn_keyword() {
        assert_eq!(
            tokens("fn fun"),
            Ok(vec![Token::Fn, ident("fun"), Token::Eof])
        );
    }

    #[test]
    fn struct_keyword() {
        assert_eq!(
            tokens("struct structure"),
            Ok(vec![Token::Struct, ident("structure"), Token::Eof])
        );
    }

    #[test]
    fn enum_keyword() {
        assert_eq!(
            tokens("enum enumerate"),
            Ok(vec![Token::Enum, ident("enumerate"), Token::Eof])
        );
    }

    #[test]
    fn match_keyword_and_fat_arrow() {
        assert_eq!(
            tokens("match matches => = > ==>"),
            Ok(vec![
                Token::Match,
                ident("matches"),
                Token::FatArrow,
                Token::Eq,
                Token::Gt,
                Token::EqEq,
                Token::Gt,
                Token::Eof
            ])
        );
    }

    #[test]
    fn impl_and_self_keywords() {
        assert_eq!(
            tokens("impl trait traits self Self selfish"),
            Ok(vec![
                Token::Impl,
                Token::Trait,
                ident("traits"),
                Token::SelfValue,
                Token::SelfType,
                ident("selfish"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn colon_colon() {
        assert_eq!(
            tokens("P::f x: : :::"),
            Ok(vec![
                ident("P"),
                Token::ColonColon,
                ident("f"),
                ident("x"),
                Token::Colon,
                Token::Colon,
                Token::ColonColon,
                Token::Colon,
                Token::Eof
            ])
        );
    }

    #[test]
    fn use_and_pub_keywords() {
        assert_eq!(
            tokens("use user pub public"),
            Ok(vec![
                Token::Use,
                ident("user"),
                Token::Pub,
                ident("public"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn return_keyword() {
        assert_eq!(tokens("return"), Ok(vec![Token::Return, Token::Eof]));
    }

    #[test]
    fn loop_control_keywords() {
        assert_eq!(
            tokens("break continue"),
            Ok(vec![Token::Break, Token::Continue, Token::Eof])
        );
    }

    #[test]
    fn keyword_prefix_is_identifier() {
        assert_eq!(tokens("letter"), Ok(vec![ident("letter"), Token::Eof]));
    }

    #[test]
    fn let_statement() {
        assert_eq!(
            tokens("let x = 1;"),
            Ok(vec![
                Token::Let,
                ident("x"),
                Token::Eq,
                Token::Int(1),
                Token::Semicolon,
                Token::Eof
            ])
        );
    }

    #[test]
    fn digit_then_letters() {
        assert_eq!(
            tokens("1x"),
            Ok(vec![Token::Int(1), ident("x"), Token::Eof])
        );
    }

    #[test]
    fn call_tokens() {
        assert_eq!(
            tokens("f(x, 1)"),
            Ok(vec![
                ident("f"),
                Token::LParen,
                ident("x"),
                Token::Comma,
                Token::Int(1),
                Token::RParen,
                Token::Eof
            ])
        );
    }

    #[test]
    fn comparison_tokens() {
        assert_eq!(
            tokens("== != < <= > >= = ="),
            Ok(vec![
                Token::EqEq,
                Token::NotEq,
                Token::Lt,
                Token::LtEq,
                Token::Gt,
                Token::GtEq,
                Token::Eq,
                Token::Eq,
                Token::Eof
            ])
        );
    }

    #[test]
    fn comparison_without_spaces() {
        assert_eq!(
            tokens("1 <= 2"),
            Ok(vec![Token::Int(1), Token::LtEq, Token::Int(2), Token::Eof])
        );
    }

    #[test]
    fn logical_tokens() {
        assert_eq!(
            tokens("! != && || !x"),
            Ok(vec![
                Token::Bang,
                Token::NotEq,
                Token::AndAnd,
                Token::OrOr,
                Token::Bang,
                ident("x"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn bitwise_tokens() {
        assert_eq!(
            tokens("& | ^ ~ << >> &= |= ^= <<= >>= << = > >="),
            Ok(vec![
                Token::Amp,
                Token::Pipe,
                Token::Caret,
                Token::Tilde,
                Token::Shl,
                Token::Gt,
                Token::Gt,
                Token::AmpEq,
                Token::PipeEq,
                Token::CaretEq,
                Token::ShlEq,
                Token::ShrEq,
                Token::Shl,
                Token::Eq,
                Token::Gt,
                Token::GtEq,
                Token::Eof
            ])
        );
    }

    #[test]
    fn compound_assignment_tokens() {
        assert_eq!(
            tokens("+= -= *= /= %= + = ->= -=>"),
            Ok(vec![
                Token::PlusEq,
                Token::MinusEq,
                Token::StarEq,
                Token::SlashEq,
                Token::PercentEq,
                Token::Plus,
                Token::Eq,
                Token::Arrow,
                Token::Eq,
                Token::MinusEq,
                Token::Gt,
                Token::Eof
            ])
        );
        assert_eq!(tokens("//= x\n%="), Ok(vec![Token::PercentEq, Token::Eof]));
    }

    #[test]
    fn display_round_trip() {
        let source = "let mut x = f ( 1 , y , true , false ) * 2 / 3 % 2 - 4 + 5 \
                      == 6 != 7 < 8 <= 9 > 10 >= 11 && ! true || false ; \
                      x += 1 ; x -= 1 ; x *= 1 ; x /= 1 ; x %= 1 ; \
                      { } if x { } else { } while x { break ; continue } \
                      fn f ( a : int ) -> int { return } [ ] [ .. ] p . x impl self \
                      \"a\\\"b\\\\c\\nd\\te\" \"a\\{{x + 1 }b{f ( \"c\" ) }\"";
        let tokens = tokens(source).unwrap();
        let printed: Vec<String> = tokens
            .iter()
            .filter(|t| **t != Token::Eof)
            .map(|t| t.to_string())
            .collect();
        assert_eq!(printed.join(" "), source);
    }

    #[test]
    fn arrow_and_minus() {
        assert_eq!(
            tokens("-> - > --> -1"),
            Ok(vec![
                Token::Arrow,
                Token::Minus,
                Token::Gt,
                Token::Minus,
                Token::Arrow,
                Token::Minus,
                Token::Int(1),
                Token::Eof
            ])
        );
    }

    #[test]
    fn dot_dot() {
        assert_eq!(
            tokens("a[1..n]"),
            Ok(vec![
                ident("a"),
                Token::LBracket,
                Token::Int(1),
                Token::DotDot,
                ident("n"),
                Token::RBracket,
                Token::Eof
            ])
        );
    }

    #[test]
    fn dot_dot_eq() {
        assert_eq!(
            tokens("0..=n ..= ..=="),
            Ok(vec![
                Token::Int(0),
                Token::DotDotEq,
                ident("n"),
                Token::DotDotEq,
                Token::DotDotEq,
                Token::Eq,
                Token::Eof
            ])
        );
    }

    #[test]
    fn dot() {
        assert_eq!(
            tokens("p.x..y"),
            Ok(vec![
                ident("p"),
                Token::Dot,
                ident("x"),
                Token::DotDot,
                ident("y"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn positions_after_two_char_token() {
        let positions: Vec<String> = tokenize("a <= b")
            .unwrap()
            .iter()
            .map(|t| t.pos.to_string())
            .collect();
        assert_eq!(positions, ["1:1", "1:3", "1:6", "1:7"]);
    }

    #[test]
    fn positions() {
        let positions: Vec<String> = tokenize("let x =\n  f(42);\n")
            .unwrap()
            .iter()
            .map(|t| t.pos.to_string())
            .collect();
        assert_eq!(
            positions,
            [
                "1:1", "1:5", "1:7", "2:3", "2:4", "2:5", "2:7", "2:8", "2:9"
            ],
        );
    }

    #[test]
    fn strings() {
        assert_eq!(
            tokens(r#"print("hi", "")"#),
            Ok(vec![
                ident("print"),
                Token::LParen,
                Token::Str("hi".to_string()),
                Token::Comma,
                Token::Str(String::new()),
                Token::RParen,
                Token::Eof
            ])
        );
    }

    #[test]
    fn string_escapes() {
        assert_eq!(
            tokens(r#""a\"b\\c\nd\te""#),
            Ok(vec![Token::Str("a\"b\\c\nd\te".to_string()), Token::Eof])
        );
    }

    #[test]
    fn interpolation() {
        let [
            Located {
                token: Token::Interp(pieces),
                pos,
            },
            eof,
        ] = &tokenize(r#""a{x}b{f("}")}""#).unwrap()[..]
        else {
            panic!("expected one interpolated string");
        };
        assert_eq!(
            (pos.to_string(), &eof.token),
            ("1:1".to_string(), &Token::Eof)
        );
        let [
            Piece::Text(a),
            Piece::Code(x),
            Piece::Text(b),
            Piece::Code(f),
        ] = &pieces[..]
        else {
            panic!("unexpected pieces {pieces:?}");
        };
        assert_eq!((a.as_str(), b.as_str()), ("a", "b"));
        let located = |tokens: &[Located]| -> Vec<String> {
            (tokens.iter())
                .map(|t| format!("{} {}", t.token, t.pos))
                .collect()
        };
        assert_eq!(located(x), ["x 1:4", "} 1:5", "end of input 1:5"]);
        assert_eq!(
            located(f),
            [
                "f 1:8",
                "( 1:9",
                "\"}\" 1:10",
                ") 1:13",
                "} 1:14",
                "end of input 1:14"
            ]
        );
    }

    #[test]
    fn strings_nested_too_deep() {
        let nested = |n| format!("{}1{}", "\"{".repeat(n), "}\"".repeat(n));
        assert!(tokens(&nested(MAX_DEPTH)).is_ok());
        assert_eq!(
            tokens(&nested(1000)),
            Err("1:513: nesting is too deep, the limit is 256".to_string())
        );
    }

    #[test]
    fn interpolation_counts_braces() {
        let token = &tokens(r#""{ {1} } }""#).unwrap()[0];
        assert_eq!(token.to_string(), r#""{{ 1 } } }""#);
        for text in [r#""\{x} \u{1b}""#, r#""\{\u{1b}{x }""#] {
            assert_eq!(tokens(text).unwrap()[0].to_string(), text);
        }
    }

    #[test]
    fn formats_in_strings() {
        for code in [
            "\"{x:8}\"",
            "\"{x:<8.10}\"",
            "\"a{x:05}b{y:.0}\"",
            "\"{x:x}{x:08b}{x:<5o}{x:X}\"",
            "\"{x:e}{x:.2e}{x:<12e}{x:012.0e}\"",
        ] {
            assert_eq!(
                tokens(code).unwrap()[0].to_string(),
                code.replace(':', " :").replace('}', " }")
            );
        }
        for size in ["#x", "#", "0x", "0b", "0e"] {
            let error = format!("1:4: {NOT_A_FORMAT}");
            assert_eq!(tokens(&format!("\"{{x:{size}}}\"")), Err(error));
        }
        for size in [
            "101",
            "101x",
            ".101",
            ".101e",
            "101e",
            "99999999999999999999999",
        ] {
            let error = "1:4: a width or a number of digits can be at most 100";
            assert_eq!(tokens(&format!("\"{{x:{size}}}\"")), Err(error.to_string()));
        }
    }

    #[test]
    fn escaped_brace_is_text() {
        assert_eq!(
            tokens(r#""\{x} }""#),
            Ok(vec![Token::Str("{x} }".to_string()), Token::Eof])
        );
        assert_eq!(tokens(r"'\{'"), Err("1:2: unknown escape: \\{".to_string()));
    }

    #[test]
    fn unterminated_interpolation() {
        assert_eq!(tokens("\"a{x"), Err("1:1: unterminated string".to_string()));
        assert_eq!(
            tokens("\"{ {x} "),
            Err("1:1: unterminated string".to_string())
        );
        // The quote after `x` opens a string in the expression.
        assert_eq!(
            tokens("\"{x\";"),
            Err("1:4: unterminated string".to_string())
        );
    }

    #[test]
    fn chars() {
        assert_eq!(
            tokens(r#"'a' 'ж' '\'' '\n' '"' '\"'"#),
            Ok(vec![
                Token::Char('a'),
                Token::Char('ж'),
                Token::Char('\''),
                Token::Char('\n'),
                Token::Char('"'),
                Token::Char('"'),
                Token::Eof
            ])
        );
        assert_eq!(
            tokens(r#""it's \'""#),
            Ok(vec![Token::Str("it's '".to_string()), Token::Eof])
        );
    }

    #[test]
    fn comment_in_string_is_text() {
        assert_eq!(
            tokens(r#""a // b""#),
            Ok(vec![Token::Str("a // b".to_string()), Token::Eof])
        );
    }

    #[test]
    fn positions_after_comment() {
        let positions: Vec<String> = tokenize("// x\n  1 // y")
            .unwrap()
            .iter()
            .map(|t| t.pos.to_string())
            .collect();
        assert_eq!(positions, ["2:3", "2:4"]);
    }

    #[test]
    fn positions_after_multiline_string() {
        let positions: Vec<String> = tokenize("\"a\nb\" x")
            .unwrap()
            .iter()
            .map(|t| t.pos.to_string())
            .collect();
        assert_eq!(positions, ["1:1", "2:4", "2:5"]);
    }

    #[test]
    fn floats() {
        assert_eq!(
            tokens("1.5 0.25 1..2 1.x t.0.1 99999999999999999999.0"),
            Ok(vec![
                Token::Float(1.5),
                Token::Float(0.25),
                Token::Int(1),
                Token::DotDot,
                Token::Int(2),
                Token::Int(1),
                Token::Dot,
                ident("x"),
                ident("t"),
                Token::Dot,
                Token::Int(0),
                Token::Dot,
                Token::Int(1),
                Token::Float(1e20),
                Token::Eof
            ])
        );
        assert_eq!(Token::Float(3.0).to_string(), "3.0");
        assert_eq!(
            tokens(&format!("1 {}.0", "9".repeat(400))),
            Err("1:3: float literal is too large".to_string())
        );
    }

    #[test]
    fn floats_with_exponents() {
        for (code, value) in [
            ("1.5e3", 1500.0),
            ("1e3", 1000.0),
            ("1e+3", 1000.0),
            ("25e-1", 2.5),
            ("0e0", 0.0),
            ("1_0.2_5e1_0", 10.25e10),
            ("1.7976931348623157e308", f64::MAX),
            ("1e-400", 0.0),
        ] {
            assert_eq!(
                tokens(code),
                Ok(vec![Token::Float(value), Token::Eof]),
                "{code}"
            );
        }
        assert_eq!(
            tokens("0x1e3 t.1e3 1..2e0 1e3.x 1else 2.e3"),
            Ok(vec![
                Token::Int(0x1e3),
                ident("t"),
                Token::Dot,
                Token::Int(1),
                ident("e3"),
                Token::Int(1),
                Token::DotDot,
                Token::Float(2.0),
                Token::Float(1000.0),
                Token::Dot,
                ident("x"),
                Token::Int(1),
                Token::Else,
                Token::Int(2),
                Token::Dot,
                ident("e3"),
                Token::Eof
            ])
        );
        for (code, error) in [
            ("1.5e", "1:5: expected digits after 'e'"),
            ("1e;", "1:3: expected digits after 'e'"),
            ("1e+", "1:4: expected digits after 'e'"),
            ("1e- 3", "1:4: expected digits after 'e'"),
            ("1e_3", "1:3: '_' in a number must be between digits"),
            ("1e3_", "1:4: '_' in a number must be between digits"),
            ("1_e3", "1:2: '_' in a number must be between digits"),
            ("1e400", "1:1: float literal is too large"),
        ] {
            assert_eq!(tokens(code), Err(error.to_string()), "{code}");
        }
    }

    #[test]
    fn integer_overflow() {
        assert_eq!(
            tokens("18446744073709551616"),
            Err("1:1: integer literal is too large".to_string())
        );
    }

    #[test]
    fn unexpected_character() {
        assert_eq!(
            tokens("1 $ 2"),
            Err("1:3: unexpected character: '$'".to_string())
        );
    }

    #[test]
    fn single_ampersand() {
        assert_eq!(
            tokens("a & &&& b"),
            Ok(vec![
                ident("a"),
                Token::Amp,
                Token::AndAnd,
                Token::Amp,
                ident("b"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn single_pipe() {
        assert_eq!(
            tokens("a | |||"),
            Ok(vec![
                ident("a"),
                Token::Pipe,
                Token::OrOr,
                Token::Pipe,
                Token::Eof
            ])
        );
    }

    #[test]
    fn question() {
        assert_eq!(
            tokens("f()?.x"),
            Ok(vec![
                ident("f"),
                Token::LParen,
                Token::RParen,
                Token::Question,
                Token::Dot,
                ident("x"),
                Token::Eof
            ])
        );
    }

    #[test]
    fn at() {
        assert_eq!(
            tokens("n@1"),
            Ok(vec![ident("n"), Token::At, Token::Int(1), Token::Eof])
        );
    }

    #[test]
    fn unterminated_string() {
        assert_eq!(
            tokens("let s = \"abc;"),
            Err("1:9: unterminated string".to_string())
        );
        assert_eq!(
            tokens("\"abc\\"),
            Err("1:1: unterminated string".to_string())
        );
    }

    #[test]
    fn unterminated_comment() {
        assert_eq!(
            tokens("1 /* a /* b */"),
            Err("1:3: unterminated comment".to_string())
        );
        assert_eq!(tokens("/*/"), Err("1:1: unterminated comment".to_string()));
    }

    #[test]
    fn raw_strings() {
        assert_eq!(
            tokens("`{\"a\\n\": '}` `` `a\n  // b` x"),
            Ok(vec![
                Token::Str("{\"a\\n\": '}".to_string()),
                Token::Str(String::new()),
                Token::Str("a\n  // b".to_string()),
                ident("x"),
                Token::Eof
            ])
        );
        let located = tokenize("`a\nb` x").unwrap();
        assert_eq!(located[1].pos.to_string(), "2:4");
        for text in ["`", "`a\\", "`a\nb\""] {
            assert_eq!(
                tokens(&format!("x {text}")),
                Err("1:3: unterminated string".to_string())
            );
        }
    }

    #[test]
    fn escapes_by_code() {
        assert_eq!(
            tokens(r#""\r\0\u{41}\u{1F600}\u{00001b}\012""#),
            Ok(vec![
                Token::Str("\r\0A\u{1f600}\u{1b}\u{0}12".to_string()),
                Token::Eof
            ])
        );
        assert_eq!(
            tokens(r"'\r' '\0' '\u{10ffff}'"),
            Ok(vec![
                Token::Char('\r'),
                Token::Char('\0'),
                Token::Char('\u{10ffff}'),
                Token::Eof
            ])
        );
    }

    #[test]
    fn wrong_escapes_by_code() {
        for text in [r#""a\u0041""#, r#""a\u""#, r#""a\u"#] {
            assert_eq!(
                tokens(text),
                Err(r"1:3: expected '{' after '\u'".to_string())
            );
        }
        for code in ["{}", "{12x}", "{1234567}", "{41", "{ 41}", "{+41}", "{4_1}"] {
            assert_eq!(
                tokens(&format!(r#""a\u{code}""#)),
                Err(r"1:3: expected 1 to 6 hex digits and '}' after '\u{'".to_string())
            );
        }
        for code in ["d800", "dfff", "110000", "ffffff"] {
            assert_eq!(
                tokens(&format!(r"'\u{{{code}}}'")),
                Err(format!("1:2: no character has the code 0x{code}"))
            );
        }
    }

    #[test]
    fn unknown_escape() {
        assert_eq!(
            tokens(r#""a\qb""#),
            Err(r"1:3: unknown escape: \q".to_string())
        );
        assert_eq!(
            tokens(r"x = '\q'"),
            Err(r"1:6: unknown escape: \q".to_string())
        );
    }

    #[test]
    fn char_literal_errors() {
        assert_eq!(tokens("''"), Err("1:1: empty char literal".to_string()));
        assert_eq!(
            tokens("x = 'ab'"),
            Err("1:5: a char literal holds one character".to_string())
        );
        assert_eq!(
            tokens("'a\n'"),
            Err("1:1: unterminated char literal".to_string())
        );
        assert_eq!(
            tokens(r"'\"),
            Err("1:1: unterminated char literal".to_string())
        );
    }
}
