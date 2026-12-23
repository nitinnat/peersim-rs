//! Expression evaluation as PeerSim gets it from JEP 2.3.0 through `GroupJep` with
//! `peersim.config.Operators`: the JavaCC grammar, the order in which the parser
//! discovers symbols, and the operator set including its wiring mistakes.

use num_bigint::{BigInt, Sign};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;

/// A value of `Operators`: `BigInteger` or `Double`.
#[derive(Clone, Debug, PartialEq)]
pub enum Number {
    Int(BigInt),
    Double(f64),
}

impl Number {
    /// `Number.intValue()`: low 32 bits of an integer, saturating cast of a double.
    pub fn int_value(&self) -> i32 {
        match self {
            Number::Int(b) => low_bits(b) as i32,
            Number::Double(d) => *d as i32,
        }
    }

    /// `Number.longValue()`: low 64 bits of an integer, saturating cast of a double.
    pub fn long_value(&self) -> i64 {
        match self {
            Number::Int(b) => low_bits(b) as i64,
            Number::Double(d) => *d as i64,
        }
    }

    /// `Number.doubleValue()`: round to nearest even, infinite when out of range.
    pub fn double_value(&self) -> f64 {
        match self {
            Number::Int(b) => big_to_f64(b),
            Number::Double(d) => *d,
        }
    }
}

fn low_bits(b: &BigInt) -> u64 {
    let (sign, digits) = b.to_u64_digits();
    let low = digits.first().copied().unwrap_or(0);
    if sign == Sign::Minus {
        low.wrapping_neg()
    } else {
        low
    }
}

fn big_to_f64(b: &BigInt) -> f64 {
    let mag = b.magnitude();
    let bits = mag.bits();
    let abs = if bits <= 64 {
        mag.to_u64_digits().first().copied().unwrap_or(0) as f64
    } else {
        let shift = bits - 64;
        let top = (mag >> shift).to_u64_digits()[0];
        let sticky = mag.trailing_zeros().is_some_and(|z| z < shift);
        if shift > 1023 {
            f64::INFINITY
        } else {
            (top | sticky as u64) as f64 * 2f64.powi(shift as i32)
        }
    };
    if b.sign() == Sign::Minus {
        -abs
    } else {
        abs
    }
}

/// What an expression evaluates to before `ConfigContainer` casts it to `Number`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Num(Number),
    Bool(bool),
    Str,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Eof,
    Int,
    Float,
    Str,
    Ident,
    Assign,
    Semi,
    Comma,
    Gt,
    Lt,
    Eq,
    Le,
    Ge,
    Ne,
    And,
    Or,
    Plus,
    Minus,
    Mul,
    Dot,
    Div,
    Mod,
    Not,
    Power,
    Cross,
    LSq,
    RSq,
    LParen,
    RParen,
}

struct Token {
    kind: Kind,
    image: String,
    start: usize,
}

enum Abort {
    Syntax,
    NoExpression,
    AssignmentDisabled,
    ImplicitMultiplicationDisabled,
    Expected(Expectation),
}

#[derive(Clone, Copy)]
enum Expectation {
    Start,
    Expression,
    Unary,
    End,
    Close(Kind),
}

const IDENTIFIERS: &[&str] = &["<INDENTIFIER1>", "<INDENTIFIER2>"];
const LITERALS: &[&str] = &[
    "<STRING_LITERAL>",
    "<INTEGER_LITERAL>",
    "<FLOATING_POINT_LITERAL>",
];
const GROUPS: &[&str] = &[r#""(""#, r#""[""#];
const UNARY: &[&str] = &[r#""+""#, r#""-""#, r#""!""#];
const END: &[&str] = &["<EOF>", r#"";""#];
const INFIX: &[&str] = &[
    r#"">""#, r#""<""#, r#""==""#, r#""<=""#, r#"">=""#, r#""!=""#, r#""&&""#, r#""||""#, r#""+""#,
    r#""-""#, r#""^""#,
];
const MULTIPLICATIVE: &[&str] = &[r#""*""#, r#"".""#, r#""^^""#, r#""/""#, r#""%""#];

const BACKSLASH: u16 = b'\\' as u16;

/// `JavaCharStream`: the input with `\uXXXX` escapes replaced. An invalid escape
/// raises an `Error` when the reader reaches it, so its position is kept.
fn char_stream(s: &[u16]) -> (Vec<u16>, Vec<(usize, usize)>, Option<usize>) {
    let mut out = Vec::with_capacity(s.len());
    let mut escapes = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] != BACKSLASH {
            out.push(s[i]);
            i += 1;
            continue;
        }
        let run = s[i..].iter().take_while(|&&c| c == BACKSLASH).count();
        let after = i + run;
        if run % 2 == 0 || s.get(after) != Some(&(b'u' as u16)) {
            out.extend(std::iter::repeat_n(BACKSLASH, run));
            i = after;
            continue;
        }
        let digits = after + s[after..].iter().take_while(|&&c| c == b'u' as u16).count();
        let value = s.get(digits..digits + 4).and_then(|hex| {
            hex.iter().try_fold(0u16, |acc, &c| {
                char::from_u32(c as u32)
                    .and_then(|c| c.to_digit(16))
                    .map(|d| acc << 4 | d as u16)
            })
        });
        match value {
            None => {
                let at = out.len();
                return (out, escapes, Some(at));
            }
            Some(v) => {
                out.extend(std::iter::repeat_n(BACKSLASH, run - 1));
                out.push(v);
                i = digits + 4;
                escapes.push((out.len(), i - out.len()));
            }
        }
    }
    (out, escapes, None)
}

fn is_digit(c: Option<u16>) -> bool {
    matches!(c, Some(c) if (b'0' as u16..=b'9' as u16).contains(&c))
}

fn is_letter(c: u16) -> bool {
    matches!(c,
        0x24 | 0x41..=0x5a | 0x5f | 0x61..=0x7a | 0xc0..=0xd6 | 0xd8..=0xf6 | 0xf8..=0xff
        | 0x100..=0x1fff | 0x3040..=0x318f | 0x3300..=0x337f | 0x3400..=0x3d2d
        | 0x4e00..=0x9fff | 0xf900..=0xfaff)
}

struct Lexer {
    chars: Vec<u16>,
    error_at: Option<usize>,
    pos: usize,
}

impl Lexer {
    fn at(&self, i: usize) -> Result<Option<u16>, Abort> {
        if self.error_at == Some(i) {
            return Err(Abort::Syntax);
        }
        Ok(self.chars.get(i).copied())
    }

    fn is(&self, i: usize, c: u8) -> Result<bool, Abort> {
        Ok(self.at(i)? == Some(c as u16))
    }

    fn token(&mut self, kind: Kind, end: usize) -> Token {
        let image = String::from_utf16_lossy(&self.chars[self.pos..end]);
        let start = self.pos;
        self.pos = end;
        Token { kind, image, start }
    }

    fn digits(&self, mut p: usize) -> Result<usize, Abort> {
        while is_digit(self.at(p)?) {
            p += 1;
        }
        Ok(p)
    }

    fn exponent(&self, p: usize) -> Result<usize, Abort> {
        if !self.is(p, b'e')? && !self.is(p, b'E')? {
            return Ok(p);
        }
        let mut q = p + 1;
        if self.is(q, b'+')? || self.is(q, b'-')? {
            q += 1;
        }
        if is_digit(self.at(q)?) {
            self.digits(q)
        } else {
            Ok(p)
        }
    }

    /// End of the comment starting at `pos`, or `None` when the text is not a
    /// complete comment and the slash is a division.
    fn comment_end(&self) -> Result<Option<usize>, Abort> {
        let mut p = self.pos + 2;
        if self.is(self.pos + 1, b'/')? {
            loop {
                match self.at(p)? {
                    None => return Ok(None),
                    Some(10) => return Ok(Some(p + 1)),
                    Some(13) => {
                        return Ok(Some(if self.is(p + 1, b'\n')? { p + 2 } else { p + 1 }))
                    }
                    Some(_) => p += 1,
                }
            }
        }
        if !self.is(self.pos + 1, b'*')? {
            return Ok(None);
        }
        // "/*" (~["*"])* "*" (~["/"] (~["*"])* "*")* "/"
        let mut after_star = false;
        let mut in_tail = false;
        loop {
            let Some(c) = self.at(p)? else {
                return Ok(None);
            };
            p += 1;
            let star = c == b'*' as u16;
            if after_star && !in_tail {
                if c == b'/' as u16 {
                    return Ok(Some(p));
                }
                in_tail = true;
            } else if star {
                in_tail = false;
                after_star = true;
            }
        }
    }

    fn two(&mut self, second: u8, single: Option<Kind>, double: Kind) -> Result<Token, Abort> {
        if self.is(self.pos + 1, second)? {
            Ok(self.token(double, self.pos + 2))
        } else {
            single
                .map(|k| self.token(k, self.pos + 1))
                .ok_or(Abort::Syntax)
        }
    }

    fn next(&mut self) -> Result<Token, Abort> {
        loop {
            let start = self.pos;
            let Some(c) = self.at(start)? else {
                return Ok(self.token(Kind::Eof, start));
            };
            if matches!(c, 32 | 9 | 10 | 13) {
                self.pos += 1;
                continue;
            }
            if is_digit(Some(c)) {
                let p = self.digits(start)?;
                if self.is(p, b'.')? {
                    let p = self.exponent(self.digits(p + 1)?)?;
                    return Ok(self.token(Kind::Float, p));
                }
                let q = self.exponent(p)?;
                return Ok(self.token(if q == p { Kind::Int } else { Kind::Float }, q));
            }
            if is_letter(c) {
                let mut p = start + 1;
                while matches!(self.at(p)?, Some(c) if is_letter(c) || is_digit(Some(c)) || c == b'.' as u16)
                {
                    p += 1;
                }
                return Ok(self.token(Kind::Ident, p));
            }
            let single = |kind| (kind, start + 1);
            let (kind, end) = match c as u8 as char {
                _ if c > 0x7f => return Err(Abort::Syntax),
                '.' => {
                    if is_digit(self.at(start + 1)?) {
                        (Kind::Float, self.exponent(self.digits(start + 1)?)?)
                    } else {
                        single(Kind::Dot)
                    }
                }
                '"' => {
                    let mut p = start + 1;
                    loop {
                        match self.at(p)?.ok_or(Abort::Syntax)? as u8 as char {
                            _ if self.chars[p] > 0x7f => p += 1,
                            '"' => break,
                            '\n' | '\r' => return Err(Abort::Syntax),
                            '\\' => {
                                let escaped = self.at(p + 1)?.ok_or(Abort::Syntax)?;
                                if !"ntbrf\\'\"".encode_utf16().any(|e| e == escaped) {
                                    return Err(Abort::Syntax);
                                }
                                p += 2;
                            }
                            _ => p += 1,
                        }
                    }
                    (Kind::Str, p + 1)
                }
                '/' => match self.comment_end()? {
                    Some(end) => {
                        self.pos = end;
                        continue;
                    }
                    None => single(Kind::Div),
                },
                '=' => return self.two(b'=', Some(Kind::Assign), Kind::Eq),
                '<' => return self.two(b'=', Some(Kind::Lt), Kind::Le),
                '>' => return self.two(b'=', Some(Kind::Gt), Kind::Ge),
                '!' => return self.two(b'=', Some(Kind::Not), Kind::Ne),
                '^' => return self.two(b'^', Some(Kind::Power), Kind::Cross),
                '&' => return self.two(b'&', None, Kind::And),
                '|' => return self.two(b'|', None, Kind::Or),
                ';' => single(Kind::Semi),
                ',' => single(Kind::Comma),
                '+' => single(Kind::Plus),
                '-' => single(Kind::Minus),
                '*' => single(Kind::Mul),
                '%' => single(Kind::Mod),
                '[' => single(Kind::LSq),
                ']' => single(Kind::RSq),
                '(' => single(Kind::LParen),
                ')' => single(Kind::RParen),
                _ => return Err(Abort::Syntax),
            };
            return Ok(self.token(kind, end));
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    UMinus,
    Not,
    And,
    Or,
    Cmp(Kind),
    /// Dot and cross products and lists: defined for vectors only, which `Operators` cannot build.
    Dot,
    Cross,
    List,
}

/// The parse tree in the order `EvaluatorVisitor` walks it: operands, then operator.
enum Instr {
    Const(Value),
    Var(String),
    Op(Op),
}

/// Stands in for the `StackOverflowError` deep nesting ends with in Java, which
/// `JEP.parseExpression` reports as a syntax error like any other.
const MAX_NESTING: u32 = 256;

struct Parser {
    lexer: Lexer,
    lookahead: VecDeque<Token>,
    symbols: Vec<String>,
    code: Vec<Instr>,
    unparsable_number: bool,
    assignment_at: Option<usize>,
    nesting: u32,
}

impl Parser {
    fn peek(&mut self, k: usize) -> Result<Kind, Abort> {
        while self.lookahead.len() < k {
            let token = self.lexer.next()?;
            self.lookahead.push_back(token);
        }
        Ok(self.lookahead[k - 1].kind)
    }

    fn consume(&mut self) -> Token {
        self.lookahead.pop_front().expect("token was peeked")
    }

    fn expect(&mut self, kind: Kind) -> Result<(), Abort> {
        if self.peek(1)? != kind {
            return Err(Abort::Expected(Expectation::Close(kind)));
        }
        self.consume();
        Ok(())
    }

    fn starts_primary(kind: Kind) -> bool {
        matches!(
            kind,
            Kind::Int | Kind::Float | Kind::Str | Kind::Ident | Kind::LParen | Kind::LSq
        )
    }

    fn starts_expression(kind: Kind) -> bool {
        matches!(kind, Kind::Plus | Kind::Minus | Kind::Not) || Self::starts_primary(kind)
    }

    fn start(&mut self) -> Result<(), Abort> {
        match self.peek(1)? {
            Kind::Eof | Kind::Semi => return Err(Abort::NoExpression),
            kind if !Self::starts_expression(kind) => {
                return Err(Abort::Expected(Expectation::Start))
            }
            _ => {}
        }
        self.expression()?;
        // whatever follows a semicolon is never read
        match self.peek(1)? {
            Kind::Eof | Kind::Semi => Ok(()),
            _ => Err(Abort::Expected(Expectation::End)),
        }
    }

    fn expression(&mut self) -> Result<(), Abort> {
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            return Err(Abort::Syntax);
        }
        // The three-token lookahead for an assignment reads tokens before the
        // variable in front of them is entered in the symbol table.
        if self.peek(1)? == Kind::Ident {
            let next = self.peek(2)?;
            self.assignment_at = Some(self.lookahead[1].start);
            if next == Kind::Assign && Self::starts_expression(self.peek(3)?) {
                self.variable();
                self.consume();
                self.expression()?;
                return Err(Abort::AssignmentDisabled);
            }
        }
        if !Self::starts_expression(self.peek(1)?) {
            return Err(Abort::Expected(Expectation::Expression));
        }
        self.binary(0)?;
        self.nesting -= 1;
        Ok(())
    }

    /// The left-associative levels from `||` down to `+ -`.
    fn binary(&mut self, level: usize) -> Result<(), Abort> {
        const LEVELS: [&[Kind]; 5] = [
            &[Kind::Or],
            &[Kind::And],
            &[Kind::Ne, Kind::Eq],
            &[Kind::Lt, Kind::Gt, Kind::Le, Kind::Ge],
            &[Kind::Plus, Kind::Minus],
        ];
        let Some(operators) = LEVELS.get(level) else {
            return self.multiplicative();
        };
        self.binary(level + 1)?;
        loop {
            let kind = self.peek(1)?;
            if !operators.contains(&kind) {
                return Ok(());
            }
            self.consume();
            self.binary(level + 1)?;
            self.code.push(Instr::Op(match kind {
                Kind::Or => Op::Or,
                Kind::And => Op::And,
                Kind::Plus => Op::Add,
                Kind::Minus => Op::Sub,
                cmp => Op::Cmp(cmp),
            }));
        }
    }

    fn multiplicative(&mut self) -> Result<(), Abort> {
        self.unary()?;
        loop {
            let kind = self.peek(1)?;
            let op = match kind {
                _ if Self::starts_primary(kind) => {
                    self.power()?;
                    return Err(Abort::ImplicitMultiplicationDisabled);
                }
                Kind::Mul => Op::Mul,
                Kind::Div => Op::Div,
                Kind::Mod => Op::Mod,
                Kind::Dot => Op::Dot,
                Kind::Cross => Op::Cross,
                _ => return Ok(()),
            };
            self.consume();
            self.unary()?;
            self.code.push(Instr::Op(op));
        }
    }

    fn unary(&mut self) -> Result<(), Abort> {
        let kind = self.peek(1)?;
        if !matches!(kind, Kind::Plus | Kind::Minus | Kind::Not) {
            return if Self::starts_primary(kind) {
                self.power()
            } else {
                Err(Abort::Expected(Expectation::Unary))
            };
        }
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            return Err(Abort::Syntax);
        }
        self.consume();
        self.unary()?;
        match kind {
            Kind::Minus => self.code.push(Instr::Op(Op::UMinus)),
            Kind::Not => self.code.push(Instr::Op(Op::Not)),
            _ => {}
        }
        self.nesting -= 1;
        Ok(())
    }

    fn power(&mut self) -> Result<(), Abort> {
        self.primary()?;
        if self.peek(1)? == Kind::Power {
            self.consume();
            self.unary()?;
            self.code.push(Instr::Op(Op::Pow));
        }
        Ok(())
    }

    fn primary(&mut self) -> Result<(), Abort> {
        match self.peek(1)? {
            Kind::Int => {
                let image = self.consume().image;
                let value = image.parse().expect("integer literal is all digits");
                self.code.push(Instr::Const(Value::Num(Number::Int(value))));
            }
            Kind::Float => match self.consume().image.parse() {
                Ok(value) => self
                    .code
                    .push(Instr::Const(Value::Num(Number::Double(value)))),
                Err(_) => self.unparsable_number = true,
            },
            Kind::Str => {
                self.consume();
                self.code.push(Instr::Const(Value::Str));
            }
            Kind::Ident => self.variable(),
            Kind::LParen => {
                self.consume();
                self.expression()?;
                self.expect(Kind::RParen)?;
            }
            Kind::LSq => {
                self.consume();
                self.expression()?;
                while self.peek(1)? == Kind::Comma {
                    self.consume();
                    self.expression()?;
                }
                self.expect(Kind::RSq)?;
                self.code.push(Instr::Op(Op::List));
            }
            _ => return Err(Abort::Syntax),
        }
        Ok(())
    }

    fn diagnostic(
        &self,
        expected: Expectation,
        input: &[u16],
        escapes: &[(usize, usize)],
    ) -> String {
        let token = &self.lookahead[0];
        let offset = if token.kind == Kind::Eof {
            input.len()
        } else {
            let prior = escapes.partition_point(|&(after, _)| after <= token.start);
            token.start + escapes[..prior].last().map_or(0, |&(_, skipped)| skipped) + 1
        };
        let (mut line, mut column, mut previous) = (1, 0, 0);
        for &c in &input[..offset] {
            if previous == 10 || (previous == 13 && c != 10) {
                line += 1;
                column = 0;
            }
            column += 1;
            if c == 9 {
                column += (8 - column % 8) % 8;
            }
            previous = c;
        }
        // JavaCC rescans the assignment lookahead when it stopped at the unexpected token.
        let assignment = self.assignment_at == Some(token.start);
        let assignment_rhs = assignment && token.kind == Kind::Assign;
        let found = |token: &Token| {
            if token.kind == Kind::Eof {
                "<EOF>".to_string()
            } else {
                token.image.clone()
            }
        };
        let mut encountered = found(token);
        if assignment_rhs {
            encountered.push(' ');
            encountered.push_str(&found(&self.lookahead[1]));
        }
        let mut message =
            format!("Encountered \"{encountered}\" at line {line}, column {column}.\nWas expecting one of:\n");
        let mut add = |groups: &[&[&str]], assignment| {
            let prefix = if assignment { r#""=" "# } else { "" };
            for &image in groups.iter().copied().flatten() {
                let suffix = if image == "<EOF>" { "" } else { "..." };
                writeln!(message, "    {prefix}{image} {suffix}").unwrap();
            }
        };
        let expression_start = &[IDENTIFIERS, UNARY, LITERALS, GROUPS];
        match expected {
            Expectation::Start => {
                add(&[END], false);
                add(expression_start, false);
            }
            Expectation::Expression => add(expression_start, false),
            Expectation::Unary => add(&[UNARY, LITERALS, IDENTIFIERS, GROUPS], false),
            Expectation::End | Expectation::Close(_) => {
                match expected {
                    Expectation::End => add(&[END], false),
                    Expectation::Close(Kind::RSq) => add(&[&[r#"",""#]], false),
                    _ => {}
                }
                add(&[INFIX], false);
                match expected {
                    Expectation::Close(Kind::RParen) => add(&[&[r#"")""#]], false),
                    Expectation::Close(Kind::RSq) => add(&[&[r#""]""#]], false),
                    _ => {}
                }
                if assignment_rhs {
                    add(expression_start, true);
                } else if assignment {
                    add(&[&[r#""=""#]], false);
                }
                add(&[LITERALS, IDENTIFIERS, GROUPS, MULTIPLICATIVE], false);
            }
        }
        message.push_str("    ");
        message
    }

    fn variable(&mut self) {
        let name = self.consume().image;
        if !self.symbols.contains(&name) {
            self.symbols.push(name.clone());
        }
        self.code.push(Instr::Var(name));
    }
}

/// A parsed expression: its symbols in the order `ConfigContainer.getSymbols` returns
/// them, and the program, absent when JEP reported an error.
pub(crate) struct Expression {
    pub symbols: Vec<String>,
    code: Result<Vec<Instr>, String>,
}

impl Expression {
    pub fn is_valid(&self) -> bool {
        self.code.is_ok()
    }
}

/// Parses like `GroupJep.parseExpression` with undeclared variables allowed. A failed
/// parse still yields the symbols met before the error, which `ConfigContainer` resolves.
pub(crate) fn parse(input: &str) -> Expression {
    let input: Vec<_> = input.encode_utf16().collect();
    let (chars, escapes, error_at) = char_stream(&input);
    let mut parser = Parser {
        lexer: Lexer {
            chars,
            error_at,
            pos: 0,
        },
        lookahead: VecDeque::new(),
        symbols: Vec::new(),
        code: Vec::new(),
        unparsable_number: false,
        assignment_at: None,
        nesting: 0,
    };
    let parsed = parser.start().and_then(|()| {
        if parser.unparsable_number {
            Err(Abort::Syntax)
        } else {
            Ok(())
        }
    });
    let code = match parsed {
        Ok(()) => Ok(parser.code),
        Err(error) => Err(match error {
            Abort::Syntax => "Syntax error".into(),
            Abort::NoExpression => "No expression entered".into(),
            Abort::AssignmentDisabled => "Syntax Error (assignment not enabled)".into(),
            Abort::ImplicitMultiplicationDisabled => {
                "Syntax Error (implicit multiplication not enabled)".into()
            }
            Abort::Expected(expected) => parser.diagnostic(expected, &input, &escapes),
        }),
    };
    Expression {
        symbols: hashtable_order(parser.symbols),
        code,
    }
}

fn hashtable_order(keys: Vec<String>) -> Vec<String> {
    let mut symbols = peersim_javacoll::JavaHashtable::new();
    for key in keys {
        symbols.insert(key, ());
    }
    symbols.into_keys().collect()
}

fn is_zero(b: &BigInt) -> bool {
    b.sign() == Sign::NoSign
}

/// `BigInteger.pow(exponent.intValue())`; `None` for its `ArithmeticException`s.
fn big_pow(base: &BigInt, exponent: &BigInt) -> Option<BigInt> {
    let exponent = u32::try_from(low_bits(exponent) as i32).ok()?;
    // BigInteger refuses results beyond 2^31 bits
    if base.bits() * exponent as u64 / 32 > 1 << 26 {
        return None;
    }
    Some(base.pow(exponent))
}

fn arithmetic(op: Op, a: &Number, b: &Number) -> Option<Number> {
    if let (Number::Int(a), Number::Int(b)) = (a, b) {
        return Some(Number::Int(match op {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div if !is_zero(b) => a / b,
            Op::Mod if !is_zero(b) => a % b,
            Op::Pow => big_pow(a, b)?,
            _ => return None,
        }));
    }
    let (a, b) = (a.double_value(), b.double_value());
    Some(Number::Double(match op {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        Op::Div => a / b,
        Op::Mod => a % b,
        Op::Pow => peersim_javamath::pow(a, b),
        _ => return None,
    }))
}

/// `Operators.compare`: an unordered pair of doubles counts as greater.
fn compare(a: &Number, b: &Number) -> i32 {
    if let (Number::Int(a), Number::Int(b)) = (a, b) {
        return a.cmp(b) as i32;
    }
    let (a, b) = (a.double_value(), b.double_value());
    if a < b {
        -1
    } else if a == b {
        0
    } else {
        1
    }
}

#[derive(Debug)]
pub(crate) enum EvaluationError<'a> {
    Parse(&'a str),
    Command(&'static str),
    UnboundVariable(String),
    Failed,
}

impl std::fmt::Display for EvaluationError<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(message) => return f.write_str(message),
            Self::Command(message) => writeln!(f, "{message}")?,
            Self::UnboundVariable(name) => writeln!(
                f,
                "Could not evaluate {name}: the variable was not found in the symbol table"
            )?,
            Self::Failed => {}
        }
        f.write_str("Error during evaluation")
    }
}

/// The operators `Operators` gets wrong, as JEP defines them: 1 for true and 0 for false.
fn logical(op: Op, a: &Number, b: &Number) -> bool {
    let (x, y) = (a.double_value(), b.double_value());
    let order = match (a, b) {
        (Number::Int(a), Number::Int(b)) => Some(a.cmp(b)),
        _ => x.partial_cmp(&y),
    };
    match op {
        Op::And => x != 0.0 && y != 0.0,
        Op::Or => x != 0.0 || y != 0.0,
        Op::Cmp(Kind::Lt) => order.is_some_and(Ordering::is_lt),
        Op::Cmp(Kind::Gt) => order.is_some_and(Ordering::is_gt),
        Op::Cmp(Kind::Le) => order.is_some_and(Ordering::is_le),
        Op::Cmp(Kind::Ge) => order.is_some_and(Ordering::is_ge),
        Op::Cmp(Kind::Ne) => order != Some(Ordering::Equal),
        _ => order == Some(Ordering::Equal),
    }
}

fn apply(
    op: Op,
    stack: &mut Vec<Value>,
    compat_1_0_5: bool,
) -> Result<Value, EvaluationError<'static>> {
    use EvaluationError::{Command, Failed};
    const INVALID_TYPE: EvaluationError<'static> = Command("Invalid parameter type");
    if !compat_1_0_5 && matches!(op, Op::And | Op::Or | Op::Cmp(_)) {
        let right = stack.pop().ok_or(Failed)?;
        let left = stack.pop().ok_or(Failed)?;
        let (Value::Num(a), Value::Num(b)) = (left, right) else {
            return Err(INVALID_TYPE);
        };
        return Ok(Value::Num(Number::Int(logical(op, &a, &b).into())));
    }
    let right = stack.pop().ok_or(Failed)?;
    Ok(match (op, right) {
        (Op::UMinus, Value::Num(Number::Int(b))) => Value::Num(Number::Int(-b)),
        (Op::UMinus, Value::Num(Number::Double(d))) => Value::Num(Number::Double(-d)),
        // "!" keeps JEP's own numeric Not: GOperatorSet never replaces it
        (Op::Not, Value::Num(n)) => {
            Value::Num(Number::Double((n.double_value() == 0.0) as u8 as f64))
        }
        // "||" is wired to GNot, which negates the right operand and leaves the left one on the stack
        (Op::Or, Value::Bool(b)) => Value::Bool(!b),
        (Op::UMinus | Op::Not | Op::Or, _) => return Err(INVALID_TYPE),
        (Op::List, _) => return Err(Command("List not defined for this group")),
        (Op::Dot, _) => {
            return Err(Command(
                "Dot: Invalid parameter type, both arguments must be vectors",
            ))
        }
        (Op::Cross, _) => {
            return Err(Command(
                "Cross: Invalid parameter type, both arguments must be vectors",
            ))
        }
        (op, right) => match (op, stack.pop().ok_or(Failed)?, right) {
            // "&&" is wired to the logical or
            (Op::And, Value::Bool(a), Value::Bool(b)) => Value::Bool(a || b),
            (Op::Cmp(kind), Value::Num(a), Value::Num(b)) => {
                let c = compare(&a, &b);
                Value::Bool(match kind {
                    Kind::Lt => c < 0,
                    Kind::Gt => c > 0,
                    Kind::Le => c <= 0,
                    Kind::Ge => c >= 0,
                    Kind::Ne => c != 0,
                    _ => c == 0,
                })
            }
            (Op::Cmp(Kind::Ne), Value::Bool(a), Value::Bool(b)) => Value::Bool(a != b),
            (Op::Cmp(Kind::Eq), Value::Bool(a), Value::Bool(b)) => Value::Bool(a == b),
            (Op::Cmp(_), Value::Bool(_), Value::Bool(_)) => {
                return Err(Command("Unknown relational operator"));
            }
            (Op::Cmp(_), ..) => return Err(Command("Invalid parameters for comparitive op")),
            (Op::And, ..) => return Err(INVALID_TYPE),
            (op, Value::Num(a), Value::Num(b)) => Value::Num(arithmetic(op, &a, &b).ok_or(Failed)?),
            _ => return Err(INVALID_TYPE),
        },
    })
}

/// `JEP.getValueAsObject`: `None` is the `null` it returns after any error. A variable
/// bound to `None` is one whose own evaluation returned `null`.
pub(crate) fn evaluate<'a>(
    expression: &'a Expression,
    variables: &HashMap<String, Option<Number>>,
    compat_1_0_5: bool,
) -> Result<Value, EvaluationError<'a>> {
    let code = expression
        .code
        .as_ref()
        .map_err(|error| EvaluationError::Parse(error))?;
    let mut stack = Vec::new();
    for instr in code {
        let value = match instr {
            Instr::Const(value) => value.clone(),
            Instr::Var(name) => Value::Num(
                variables
                    .get(name)
                    .cloned()
                    .flatten()
                    .ok_or_else(|| EvaluationError::UnboundVariable(name.clone()))?,
            ),
            Instr::Op(op) => apply(*op, &mut stack, compat_1_0_5)?,
        };
        stack.push(value);
    }
    if stack.len() == 1 {
        stack.pop().ok_or(EvaluationError::Failed)
    } else {
        Err(EvaluationError::Failed)
    }
}
