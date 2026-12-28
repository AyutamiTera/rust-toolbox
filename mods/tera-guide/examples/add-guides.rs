//! Compiles guide files of the original TERA Guide into `assets/guide.bin`.
//!
//!     cargo run -p toolbox-mod-tera-guide --example add-guides -- guides\3303.js ...
//!
//! The number in the file name is the dungeon and the first comment is its name. A guide that
//! is there already is replaced. It knows the JavaScript that guides are usually made of and
//! stops at anything else. Then write `assets/dungeons.json` for the settings page:
//! run the test `the_page_has_the_name_of_every_guide` with WRITE_DUNGEONS=1.
//! Set GUIDE_BIN to work on another file.
use anyhow::{anyhow, bail, ensure, Context as _, Result};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

// ---- Reading JavaScript ----

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Name(String),
    Text(String),
    Number(f64),
    /// Texts, and the code between them.
    Template(Vec<String>, Vec<Vec<(Token, usize)>>),
    Sign(&'static str),
    End,
}
const SIGNS: [&str; 45] = [
    "===", "!==", "...", "=>", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "{", "}", "(", ")", "[", "]", ";", ",", ".", "?",
    ":", "=", "<", ">", "+", "-", "*", "/", "%", "!", "&", "|", "^", "~", "@", "#", "\\", "`", "$",
];
fn tokens(source: &str) -> Result<Vec<(Token, usize)>> {
    let chars: Vec<char> = source.chars().collect();
    let (mut found, mut at, mut line) = (Vec::new(), 0, 1);
    let escape = |at: &mut usize| -> Result<char> {
        *at += 1;
        let c = *chars.get(*at).context("Unfinished text")?;
        Ok(match c {
            'n' => '\n',
            't' => '\t',
            '\\' | '\'' | '"' | '`' | '$' | '/' => c,
            _ => bail!("Unknown escape \\{c}"),
        })
    };
    while at < chars.len() {
        let c = chars[at];
        let rest = |text: &str| text.chars().enumerate().all(|(i, c)| chars.get(at + i) == Some(&c));
        if c == '\n' {
            line += 1;
            at += 1;
        } else if c.is_whitespace() || c == '\u{feff}' {
            at += 1;
        } else if rest("//") {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if rest("/*") {
            at += 2;
            while !(chars.get(at) == Some(&'*') && chars.get(at + 1) == Some(&'/')) {
                line += usize::from(*chars.get(at).context("Unfinished comment")? == '\n');
                at += 1;
            }
            at += 2;
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = at;
            while at < chars.len() && (chars[at].is_alphanumeric() || matches!(chars[at], '_' | '$')) {
                at += 1;
            }
            found.push((Token::Name(chars[start..at].iter().collect()), line));
        } else if c.is_ascii_digit() {
            let start = at;
            while at < chars.len() && (chars[at].is_ascii_alphanumeric() || chars[at] == '.') {
                at += 1;
            }
            let text: String = chars[start..at].iter().collect();
            found.push((Token::Number(text.parse().map_err(|_| anyhow!("Line {line}: number {text}"))?), line));
        } else if c == '"' || c == '\'' {
            let mut text = String::new();
            at += 1;
            while chars.get(at) != Some(&c) {
                match chars.get(at) {
                    None | Some('\n') => bail!("Line {line}: unfinished text"),
                    Some('\\') => text.push(escape(&mut at)?),
                    Some(c) => text.push(*c),
                }
                at += 1;
            }
            at += 1;
            found.push((Token::Text(text), line));
        } else if c == '`' {
            let (mut texts, mut codes) = (vec![String::new()], Vec::new());
            at += 1;
            while chars.get(at) != Some(&'`') {
                match *chars.get(at).with_context(|| format!("Line {line}: unfinished template"))? {
                    '\\' => texts.last_mut().unwrap().push(escape(&mut at)?),
                    '$' if chars.get(at + 1) == Some(&'{') => {
                        let (start, mut depth) = (at + 2, 1);
                        at += 2;
                        while depth > 0 {
                            match chars.get(at).with_context(|| format!("Line {line}: unfinished template"))? {
                                '{' => depth += 1,
                                '}' => depth -= 1,
                                '`' => bail!("Line {line}: a template in a template"),
                                _ => {}
                            }
                            at += 1;
                        }
                        at -= 1;
                        codes.push(tokens(&chars[start..at].iter().collect::<String>())?);
                        texts.push(String::new());
                    }
                    c => {
                        line += usize::from(c == '\n');
                        texts.last_mut().unwrap().push(c);
                    }
                }
                at += 1;
            }
            at += 1;
            found.push((Token::Template(texts, codes), line));
        } else {
            let sign = SIGNS.iter().find(|sign| rest(sign)).with_context(|| format!("Line {line}: unknown sign {c}"))?;
            at += sign.len();
            found.push((Token::Sign(sign), line));
        }
    }
    found.push((Token::End, line));
    Ok(found)
}

#[derive(Clone, Debug)]
enum Code {
    Undefined,
    Value(Value),
    Name(String),
    Template(Vec<String>, Vec<Code>),
    Array(Vec<Code>),
    Object(Vec<(String, Code)>),
    Function(Function),
    Member(Box<Code>, Box<Code>),
    Call(Box<Code>, Vec<Code>),
    Unary(&'static str, Box<Code>),
    Binary(&'static str, Box<Code>, Box<Code>),
    /// `&&` or `||`
    Logic(bool, Box<Code>, Box<Code>),
    Choice(Box<Code>, Box<Code>, Box<Code>),
    Assign(Box<Code>, Box<Code>),
    /// `++` and `--` after something: its old value.
    Step(&'static str, Box<Code>),
}
#[derive(Clone, Debug)]
struct Function {
    params: Vec<(String, Option<Code>)>,
    body: Vec<Line>,
}
#[derive(Clone, Debug)]
enum Line {
    Declare(String, Option<Code>),
    Function(String, Function),
    If(Code, Box<Line>, Option<Box<Line>>),
    Return(Option<Code>),
    Block(Vec<Line>),
    /// Several without a scope of their own.
    Lines(Vec<Line>),
    Run(Code),
}
struct Parser {
    tokens: Vec<(Token, usize)>,
    at: usize,
}
impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }
    fn next(&mut self) -> Token {
        let token = self.tokens[self.at].0.clone();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }
    fn wrong<T>(&self) -> Result<T> {
        bail!("Line {}: can't compile {:?}", self.tokens[self.at].1, self.peek())
    }
    fn is(&mut self, sign: &str) -> bool {
        let found = matches!(self.peek(), Token::Sign(s) if *s == sign);
        if found {
            self.next();
        }
        found
    }
    fn word(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Token::Name(name) if name == word);
        if found {
            self.next();
        }
        found
    }
    fn expect(&mut self, sign: &str) -> Result<()> {
        if self.is(sign) { Ok(()) } else { self.wrong().with_context(|| format!("Expected {sign}")) }
    }
    fn name(&mut self) -> Result<String> {
        const OTHERS: [&str; 22] = [
            "var", "for", "while", "do", "switch", "case", "class", "try", "throw", "delete", "typeof", "in", "of", "instanceof", "async", "await", "yield",
            "this", "super", "break", "continue", "void",
        ];
        match self.peek() {
            Token::Name(name) if !OTHERS.contains(&name.as_str()) => match self.next() {
                Token::Name(name) => Ok(name),
                _ => unreachable!(),
            },
            _ => self.wrong(),
        }
    }
    fn lines(&mut self) -> Result<Vec<Line>> {
        let mut lines = Vec::new();
        while !matches!(self.peek(), Token::End | Token::Sign("}")) {
            lines.push(self.line()?);
        }
        Ok(lines)
    }
    fn block(&mut self) -> Result<Vec<Line>> {
        self.expect("{")?;
        let lines = self.lines()?;
        self.expect("}")?;
        Ok(lines)
    }
    /// A line ends with `;`, before `}`, or with the line in the file.
    fn end(&mut self) -> Result<()> {
        let new_line = self.at > 0 && self.tokens[self.at].1 > self.tokens[self.at - 1].1;
        if self.is(";") || new_line || matches!(self.peek(), Token::End | Token::Sign("}")) { Ok(()) } else { self.wrong() }
    }
    fn line(&mut self) -> Result<Line> {
        if matches!(self.peek(), Token::Sign("{")) {
            return Ok(Line::Block(self.block()?));
        }
        if self.is(";") {
            return Ok(Line::Lines(vec![]));
        }
        if self.word("const") || self.word("let") {
            let mut lines = Vec::new();
            loop {
                let name = self.name()?;
                let value = if self.is("=") { Some(self.code()?) } else { None };
                lines.push(Line::Declare(name, value));
                if !self.is(",") {
                    break;
                }
            }
            self.end()?;
            return Ok(Line::Lines(lines));
        }
        if self.word("function") {
            let name = self.name()?;
            self.expect("(")?;
            let params = self.params()?;
            return Ok(Line::Function(name, Function { params, body: self.block()? }));
        }
        if self.word("if") {
            self.expect("(")?;
            let test = self.code()?;
            self.expect(")")?;
            let then = Box::new(self.line()?);
            let other = if self.word("else") { Some(Box::new(self.line()?)) } else { None };
            return Ok(Line::If(test, then, other));
        }
        if self.word("return") {
            let same_line = self.tokens[self.at].1 == self.tokens[self.at - 1].1;
            let value = if same_line && !matches!(self.peek(), Token::Sign(";" | "}") | Token::End) { Some(self.code()?) } else { None };
            self.end()?;
            return Ok(Line::Return(value));
        }
        let code = self.code()?;
        self.end()?;
        Ok(Line::Run(code))
    }
    /// After the `(`.
    fn params(&mut self) -> Result<Vec<(String, Option<Code>)>> {
        let mut params = Vec::new();
        while !self.is(")") {
            let name = self.name()?;
            params.push((name, if self.is("=") { Some(self.code()?) } else { None }));
            if !self.is(",") {
                self.expect(")")?;
                break;
            }
        }
        Ok(params)
    }
    fn arrow(&mut self, params: Vec<(String, Option<Code>)>) -> Result<Code> {
        let body = if matches!(self.peek(), Token::Sign("{")) { self.block()? } else { vec![Line::Return(Some(self.code()?))] };
        Ok(Code::Function(Function { params, body }))
    }
    fn code(&mut self) -> Result<Code> {
        let start = self.at;
        if self.is("(") {
            if let Ok(params) = self.params() {
                if self.is("=>") {
                    return self.arrow(params);
                }
            }
            self.at = start;
        } else if let Ok(name) = self.name() {
            if self.is("=>") {
                return self.arrow(vec![(name, None)]);
            }
            self.at = start;
        }
        let left = self.binary(0)?;
        if self.is("?") {
            let yes = self.code()?;
            self.expect(":")?;
            return Ok(Code::Choice(Box::new(left), Box::new(yes), Box::new(self.code()?)));
        }
        for (sign, op) in [("=", ""), ("+=", "+"), ("-=", "-"), ("*=", "*"), ("/=", "/")] {
            if self.is(sign) {
                ensure!(matches!(left, Code::Name(_) | Code::Member(..)), "Line {}: can't assign", self.tokens[self.at].1);
                let mut value = self.code()?;
                if !op.is_empty() {
                    ensure!(matches!(left, Code::Name(_)), "Line {}: only variables can be changed like this", self.tokens[self.at].1);
                    value = Code::Binary(op, Box::new(left.clone()), Box::new(value));
                }
                return Ok(Code::Assign(Box::new(left), Box::new(value)));
            }
        }
        Ok(left)
    }
    fn binary(&mut self, level: usize) -> Result<Code> {
        const LEVELS: [&[&str]; 7] = [&["||"], &["&&"], &["===", "!==", "==", "!="], &["<", ">", "<=", ">="], &["+", "-"], &["*", "/", "%"], &[]];
        if LEVELS[level].is_empty() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        while let Token::Sign(sign) = *self.peek() {
            if !LEVELS[level].contains(&sign) {
                break;
            }
            self.next();
            let (a, b) = (Box::new(left), Box::new(self.binary(level + 1)?));
            left = match sign {
                "&&" => Code::Logic(true, a, b),
                "||" => Code::Logic(false, a, b),
                _ => Code::Binary(sign, a, b),
            };
        }
        Ok(left)
    }
    fn unary(&mut self) -> Result<Code> {
        if self.is("!") {
            return Ok(Code::Unary("!", Box::new(self.unary()?)));
        }
        if self.is("-") {
            return Ok(match self.unary()? {
                Code::Value(Value::Number(n)) => Code::Value(number(-n.as_f64().unwrap())),
                code => Code::Unary("-", Box::new(code)),
            });
        }
        let code = self.primary()?;
        for (sign, op) in [("++", "+"), ("--", "-")] {
            if self.is(sign) {
                ensure!(matches!(code, Code::Name(_)), "Line {}: only variables can be counted", self.tokens[self.at].1);
                return Ok(Code::Step(op, Box::new(code)));
            }
        }
        Ok(code)
    }
    fn arguments(&mut self, end: &str) -> Result<Vec<Code>> {
        let mut found = Vec::new();
        while !self.is(end) {
            found.push(self.code()?);
            if !self.is(",") {
                self.expect(end)?;
                break;
            }
        }
        Ok(found)
    }
    fn primary(&mut self) -> Result<Code> {
        // Making something new is a call here.
        let new = self.word("new");
        let mut code = match self.peek().clone() {
            Token::Number(n) => {
                self.next();
                Code::Value(number(n))
            }
            Token::Text(text) => {
                self.next();
                Code::Value(json!(text))
            }
            Token::Template(texts, codes) => {
                self.next();
                let codes = codes.into_iter().map(|tokens| {
                    let mut inner = Parser { tokens, at: 0 };
                    let code = inner.code()?;
                    if matches!(inner.peek(), Token::End) { Ok(code) } else { inner.wrong() }
                });
                Code::Template(texts, codes.collect::<Result<_>>()?)
            }
            Token::Sign("(") => {
                self.next();
                let code = self.code()?;
                self.expect(")")?;
                code
            }
            Token::Sign("[") => {
                self.next();
                Code::Array(self.arguments("]")?)
            }
            Token::Sign("{") => {
                self.next();
                let mut entries: Vec<(String, Code)> = Vec::new();
                while !self.is("}") {
                    let (key, short) = match self.next() {
                        Token::Text(text) => (text, false),
                        Token::Number(n) => (number(n).to_string(), false),
                        Token::Name(name) => (name, true),
                        _ => return self.wrong(),
                    };
                    let value = if self.is(":") {
                        self.code()?
                    } else if short {
                        Code::Name(key.clone())
                    } else {
                        return self.wrong();
                    };
                    // The last one counts, in the place of the first.
                    match entries.iter_mut().find(|(other, _)| *other == key) {
                        Some(entry) => entry.1 = value,
                        None => entries.push((key, value)),
                    }
                    if !self.is(",") {
                        self.expect("}")?;
                        break;
                    }
                }
                Code::Object(entries)
            }
            Token::Name(name) => match name.as_str() {
                "true" | "false" | "null" => {
                    self.next();
                    Code::Value(serde_json::from_str(&name)?)
                }
                "function" => {
                    self.next();
                    if !matches!(self.peek(), Token::Sign("(")) {
                        self.name()?;
                    }
                    self.expect("(")?;
                    let params = self.params()?;
                    Code::Function(Function { params, body: self.block()? })
                }
                _ => Code::Name(self.name()?),
            },
            _ => return self.wrong(),
        };
        let mut called = false;
        loop {
            if self.is(".") {
                let Token::Name(name) = self.next() else { return self.wrong() };
                code = Code::Member(Box::new(code), Box::new(Code::Value(json!(name))));
            } else if self.is("[") {
                let key = self.code()?;
                self.expect("]")?;
                code = Code::Member(Box::new(code), Box::new(key));
            } else if self.is("(") {
                code = Code::Call(Box::new(code), self.arguments(")")?);
                called = true;
            } else {
                break;
            }
        }
        ensure!(!new || called, "Line {}: new without ()", self.tokens[self.at].1);
        Ok(code)
    }
}
fn number(n: f64) -> Value {
    if n.fract() == 0. && n.abs() < 9e15 { json!(n as i64) } else { json!(n) }
}

// ---- Writing what `src/compiled.rs` runs ----

/// The parts of the file. Only the first and the last are long.
struct Image {
    strings: Vec<String>,
    known: HashMap<String, u32>,
    constants: Vec<u32>,
    modules: Vec<(u32, u32, u32)>,
    /// Kind, registers, start and length, as they are in the file.
    functions: Vec<[u8; 17]>,
    bytes: Vec<u8>,
}
impl Image {
    fn read(file: &[u8]) -> Result<Self> {
        ensure!(file.starts_with(b"TGBC0001"), "This isn't a guide file");
        let mut at = 8;
        let mut take = |count: usize| {
            at += count;
            file.get(at - count..at).context("The guide file is too short")
        };
        let int = |take: &mut dyn FnMut(usize) -> Result<&'static [u8]>| Ok::<_, anyhow::Error>(u32::from_le_bytes(take(4)?.try_into()?));
        // The file is needed until the end anyway.
        let mut take = |count: usize| take(count).map(|bytes| &*Box::leak(bytes.to_vec().into_boxed_slice()));
        let mut strings = Vec::new();
        for _ in 0..int(&mut take)? {
            let length = int(&mut take)? as usize;
            strings.push(String::from_utf8(take(length)?.to_vec())?);
        }
        let constants = (0..int(&mut take)?).map(|_| int(&mut take)).collect::<Result<_>>()?;
        let modules = (0..int(&mut take)?).map(|_| Ok((int(&mut take)?, int(&mut take)?, int(&mut take)?))).collect::<Result<_>>()?;
        let functions = (0..int(&mut take)?).map(|_| Ok(take(17)?.try_into()?)).collect::<Result<_>>()?;
        let length = int(&mut take)? as usize;
        let bytes = take(length)?.to_vec();
        let known = strings.iter().enumerate().map(|(at, text)| (text.clone(), at as u32)).collect();
        Ok(Self { strings, known, constants, modules, functions, bytes })
    }
    fn write(&self) -> Vec<u8> {
        let mut out = b"TGBC0001".to_vec();
        let int = |out: &mut Vec<u8>, n: usize| out.extend((n as u32).to_le_bytes());
        int(&mut out, self.strings.len());
        for text in &self.strings {
            int(&mut out, text.len());
            out.extend(text.as_bytes());
        }
        int(&mut out, self.constants.len());
        self.constants.iter().for_each(|&id| int(&mut out, id as usize));
        int(&mut out, self.modules.len());
        for &(name, entry, title) in &self.modules {
            [name, entry, title].iter().for_each(|&id| int(&mut out, id as usize));
        }
        int(&mut out, self.functions.len());
        self.functions.iter().for_each(|function| out.extend(function));
        int(&mut out, self.bytes.len());
        out.extend(&self.bytes);
        out
    }
    fn text(&mut self, text: &str) -> u32 {
        if let Some(&id) = self.known.get(text) {
            return id;
        }
        self.strings.push(text.to_owned());
        self.known.insert(text.to_owned(), self.strings.len() as u32 - 1);
        self.strings.len() as u32 - 1
    }
    fn constant(&mut self, value: &Value) -> Result<u32> {
        let text = self.text(&serde_json::to_string(value)?);
        if let Some(at) = self.constants.iter().position(|&id| id == text) {
            return Ok(at as u32);
        }
        self.constants.push(text);
        Ok(self.constants.len() as u32 - 1)
    }
    fn module(&mut self, name: &str, title: &str, entry: u16) {
        let (id, title) = (self.text(name), self.text(title));
        self.modules.retain(|module| module.0 != id);
        let place = self.modules.iter().position(|module| self.strings[module.0 as usize].as_str() > name || self.strings[module.0 as usize].starts_with("core/"));
        self.modules.insert(place.unwrap_or(self.modules.len()), (id, entry.into(), title));
    }
    fn function(&mut self, function: &Function, program: bool) -> Result<u16> {
        // Its number comes before those of the functions in it.
        let id = u16::try_from(self.functions.len()).context("Too many functions")?;
        self.functions.push([0; 17]);
        let mut w = Writer { image: self, code: vec![STEP], registers: 0, scopes: 1, lists: 0 };
        for (index, (name, default)) in function.params.iter().enumerate() {
            let arg = w.register()?;
            w.op(ARG, &[arg, index as u16]);
            let mut value = arg;
            if let Some(default) = default {
                value = w.register()?;
                w.op(MOV, &[value, arg]);
                let given = w.jump(JMP_IF_NOT_UNDEF, Some(arg));
                let other = w.code(default, 0)?;
                w.op(MOV, &[value, other]);
                w.land(given);
            }
            w.named(DECLARE, 0, name, value);
        }
        w.lines(&function.body, 0)?;
        w.code.push(RETURN_UNDEF);
        let (code, registers, scopes, lists) = (w.code, w.registers, w.scopes, w.lists);
        let mut meta = vec![u8::from(program)];
        for count in [registers, scopes, lists, 0] {
            meta.extend(count.to_le_bytes());
        }
        meta.extend((self.bytes.len() as u32).to_le_bytes());
        meta.extend((code.len() as u32).to_le_bytes());
        self.functions[id as usize] = meta.try_into().unwrap();
        self.bytes.extend(code);
        Ok(id)
    }
}
// The same numbers as in `src/compiled.rs`.
const STEP: u8 = 1;
const ARG: u8 = 2;
const UNDEF: u8 = 4;
const NULL: u8 = 5;
const BOOL: u8 = 6;
const NUM: u8 = 7;
const TEXT: u8 = 9;
const FUNC: u8 = 11;
const CONST: u8 = 12;
const MOV: u8 = 13;
const CHILD_ENV: u8 = 14;
const DECLARE: u8 = 15;
const ASSIGN: u8 = 16;
const VAR: u8 = 17;
const GET: u8 = 18;
const GET_STR: u8 = 19;
const SET: u8 = 20;
const SET_STR: u8 = 21;
const UNARY: u8 = 24;
const BINARY: u8 = 25;
const VEC_NEW: u8 = 26;
const VEC_PUSH: u8 = 27;
const ARRAY: u8 = 29;
const CALL: u8 = 30;
const OBJECT: u8 = 31;
const TEMPLATE: u8 = 32;
const JMP: u8 = 34;
const JMP_IF_FALSE: u8 = 35;
const JMP_IF_TRUE: u8 = 36;
const JMP_IF_NOT_UNDEF: u8 = 37;
const RETURN: u8 = 49;
const RETURN_UNDEF: u8 = 50;

struct Writer<'a> {
    image: &'a mut Image,
    code: Vec<u8>,
    registers: u16,
    scopes: u16,
    lists: u16,
}
fn one_more(count: &mut u16) -> Result<u16> {
    *count = count.checked_add(1).context("The function is too long")?;
    Ok(*count - 1)
}
impl Writer<'_> {
    fn register(&mut self) -> Result<u16> {
        one_more(&mut self.registers)
    }
    fn op(&mut self, op: u8, numbers: &[u16]) {
        self.code.push(op);
        numbers.iter().for_each(|n| self.code.extend(n.to_le_bytes()));
    }
    fn text(&mut self, text: &str) {
        let id = self.image.text(text);
        self.code.extend(id.to_le_bytes());
    }
    /// DECLARE or ASSIGN.
    fn named(&mut self, op: u8, scope: u16, name: &str, value: u16) {
        self.op(op, &[scope]);
        self.text(name);
        self.code.extend(value.to_le_bytes());
    }
    /// Where to write the target once it is known.
    fn jump(&mut self, op: u8, test: Option<u16>) -> usize {
        self.op(op, test.as_slice());
        self.code.extend([0; 4]);
        self.code.len() - 4
    }
    fn land(&mut self, jump: usize) {
        let here = self.code.len() as u32;
        self.code[jump..jump + 4].copy_from_slice(&here.to_le_bytes());
    }
    fn lines(&mut self, lines: &[Line], scope: u16) -> Result<()> {
        for line in lines {
            if let Line::Function(name, function) = line {
                let value = self.made(function, scope)?;
                self.named(DECLARE, scope, name, value);
            }
        }
        lines.iter().try_for_each(|line| self.line(line, scope))
    }
    fn line(&mut self, line: &Line, scope: u16) -> Result<()> {
        match line {
            // Was done at the start.
            Line::Function(..) => {}
            Line::Declare(name, value) => {
                let value = self.code(value.as_ref().unwrap_or(&Code::Undefined), scope)?;
                self.named(DECLARE, scope, name, value);
            }
            Line::If(test, then, other) => {
                let test = self.code(test, scope)?;
                let no = self.jump(JMP_IF_FALSE, Some(test));
                self.line(then, scope)?;
                if let Some(other) = other {
                    let done = self.jump(JMP, None);
                    self.land(no);
                    self.line(other, scope)?;
                    self.land(done);
                } else {
                    self.land(no);
                }
            }
            Line::Return(None) => self.code.push(RETURN_UNDEF),
            Line::Return(Some(value)) => {
                let value = self.code(value, scope)?;
                self.op(RETURN, &[value]);
            }
            Line::Block(lines) => {
                let inner = one_more(&mut self.scopes)?;
                self.op(CHILD_ENV, &[inner, scope]);
                self.lines(lines, inner)?;
            }
            Line::Lines(lines) => lines.iter().try_for_each(|line| self.line(line, scope))?,
            Line::Run(code) => {
                self.code(code, scope)?;
            }
        }
        Ok(())
    }
    fn made(&mut self, function: &Function, scope: u16) -> Result<u16> {
        let id = self.image.function(function, false)?;
        let to = self.register()?;
        self.op(FUNC, &[to, id, scope]);
        Ok(to)
    }
    /// Fills a list, for an array or a call.
    fn list(&mut self, items: &[Code], scope: u16) -> Result<u16> {
        // All first: what is in them uses lists as well.
        let items = items.iter().map(|item| self.code(item, scope)).collect::<Result<Vec<_>>>()?;
        let list = one_more(&mut self.lists)?;
        self.op(VEC_NEW, &[list]);
        items.into_iter().for_each(|item| self.op(VEC_PUSH, &[list, item]));
        Ok(list)
    }
    /// Which register has the result.
    fn code(&mut self, code: &Code, scope: u16) -> Result<u16> {
        if let (Code::Array(_) | Code::Object(_), Some(value)) = (code, fixed(code)) {
            let (id, to) = (self.image.constant(&value)?, self.register()?);
            self.op(CONST, &[to]);
            self.code.extend(id.to_le_bytes());
            return Ok(to);
        }
        Ok(match code {
            Code::Undefined => {
                let to = self.register()?;
                self.op(UNDEF, &[to]);
                to
            }
            Code::Value(value) => {
                let to = self.register()?;
                match value {
                    Value::Null => self.op(NULL, &[to]),
                    Value::Bool(yes) => {
                        self.op(BOOL, &[to]);
                        self.code.push(u8::from(*yes));
                    }
                    Value::Number(n) => {
                        self.op(NUM, &[to]);
                        self.code.extend(n.as_f64().unwrap().to_le_bytes());
                    }
                    Value::String(text) => {
                        self.op(TEXT, &[to]);
                        self.text(text);
                    }
                    _ => unreachable!(),
                }
                to
            }
            Code::Name(name) => {
                let to = self.register()?;
                self.op(VAR, &[to, scope]);
                self.text(name);
                to
            }
            Code::Template(texts, codes) => {
                let values = codes.iter().map(|code| self.code(code, scope)).collect::<Result<Vec<_>>>()?;
                let to = self.register()?;
                self.op(TEMPLATE, &[to, (texts.len() + values.len()) as u16]);
                for (index, text) in texts.iter().enumerate() {
                    self.code.push(0);
                    self.text(text);
                    if let Some(value) = values.get(index) {
                        self.op(1, &[*value]);
                    }
                }
                to
            }
            Code::Array(items) => {
                let (list, to) = (self.list(items, scope)?, self.register()?);
                self.op(ARRAY, &[to, list]);
                to
            }
            Code::Object(entries) => {
                let values = entries.iter().map(|(_, code)| self.code(code, scope)).collect::<Result<Vec<_>>>()?;
                let to = self.register()?;
                self.op(OBJECT, &[to, entries.len() as u16]);
                for ((key, _), value) in entries.iter().zip(values) {
                    self.code.push(0);
                    self.text(key);
                    self.code.extend(value.to_le_bytes());
                }
                to
            }
            Code::Function(function) => self.made(function, scope)?,
            Code::Member(from, key) => {
                let from = self.code(from, scope)?;
                if let Code::Value(Value::String(key)) = &**key {
                    let to = self.register()?;
                    self.op(GET_STR, &[to, from]);
                    self.text(key);
                    to
                } else {
                    let (key, to) = (self.code(key, scope)?, self.register()?);
                    self.op(GET, &[to, from, key]);
                    to
                }
            }
            Code::Call(function, arguments) => {
                let function = self.code(function, scope)?;
                let (list, to) = (self.list(arguments, scope)?, self.register()?);
                self.op(CALL, &[to, function, list, scope]);
                to
            }
            Code::Unary(op, value) => {
                let (value, to) = (self.code(value, scope)?, self.register()?);
                self.op(UNARY, &[to]);
                self.text(op);
                self.code.extend(value.to_le_bytes());
                to
            }
            Code::Binary(op, a, b) => {
                let (a, b) = (self.code(a, scope)?, self.code(b, scope)?);
                self.binary(op, a, b)?
            }
            Code::Logic(and, a, b) => {
                let (a, to) = (self.code(a, scope)?, self.register()?);
                self.op(MOV, &[to, a]);
                let done = self.jump(if *and { JMP_IF_FALSE } else { JMP_IF_TRUE }, Some(a));
                let b = self.code(b, scope)?;
                self.op(MOV, &[to, b]);
                self.land(done);
                to
            }
            Code::Choice(test, yes, no) => {
                let (test, to) = (self.code(test, scope)?, self.register()?);
                let other = self.jump(JMP_IF_FALSE, Some(test));
                let yes = self.code(yes, scope)?;
                self.op(MOV, &[to, yes]);
                let done = self.jump(JMP, None);
                self.land(other);
                let no = self.code(no, scope)?;
                self.op(MOV, &[to, no]);
                self.land(done);
                to
            }
            Code::Assign(to, value) => match &**to {
                Code::Name(name) => {
                    let value = self.code(value, scope)?;
                    self.named(ASSIGN, scope, name, value);
                    value
                }
                Code::Member(object, key) => {
                    let object = self.code(object, scope)?;
                    if let Code::Value(Value::String(key)) = &**key {
                        let value = self.code(value, scope)?;
                        self.op(SET_STR, &[object]);
                        self.text(key);
                        self.code.extend(value.to_le_bytes());
                        value
                    } else {
                        let (key, value) = (self.code(key, scope)?, self.code(value, scope)?);
                        self.op(SET, &[object, key, value]);
                        value
                    }
                }
                _ => bail!("Can't assign to this"),
            },
            Code::Step(op, name) => {
                let Code::Name(text) = &**name else { bail!("Can't count this") };
                let (old, one) = (self.code(name, scope)?, self.code(&Code::Value(json!(1)), scope)?);
                let next = self.binary(op, old, one)?;
                self.named(ASSIGN, scope, text, next);
                old
            }
        })
    }
    fn binary(&mut self, op: &str, a: u16, b: u16) -> Result<u16> {
        let to = self.register()?;
        self.op(BINARY, &[to]);
        self.text(op);
        [a, b].iter().for_each(|n| self.code.extend(n.to_le_bytes()));
        Ok(to)
    }
}
/// Something that is always the same can be kept as JSON.
fn fixed(code: &Code) -> Option<Value> {
    match code {
        Code::Value(value) => Some(value.clone()),
        Code::Array(items) => items.iter().map(fixed).collect::<Option<Vec<_>>>().map(Value::Array),
        Code::Object(entries) => entries.iter().map(|(key, code)| Some((key.clone(), fixed(code)?))).collect::<Option<Map<_, _>>>().map(Value::Object),
        _ => None,
    }
}

fn main() -> Result<()> {
    let bin = std::env::var_os("GUIDE_BIN").map_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/assets/guide.bin").into(), std::path::PathBuf::from);
    let mut image = Image::read(&std::fs::read(&bin)?)?;
    let files: Vec<_> = std::env::args_os().skip(1).map(std::path::PathBuf::from).collect();
    ensure!(!files.is_empty(), "Name the guide files to add");
    for file in files {
        let add = || -> Result<(String, String, Function)> {
            let source = std::fs::read_to_string(&file)?;
            let name = file.file_stem().and_then(|name| name.to_str()).context("The file needs a number as its name")?.to_owned();
            ensure!(name.starts_with(|c: char| c.is_ascii_digit()), "The file needs a number as its name");
            let comment = source.trim_start_matches('\u{feff}').lines().next().and_then(|line| line.strip_prefix("//"));
            let title = comment.map(str::trim).filter(|title| !title.is_empty()).context("The first line has to be a comment with the name")?;
            let mut parser = Parser { tokens: tokens(&source)?, at: 0 };
            let body = parser.lines()?;
            if !matches!(parser.peek(), Token::End) {
                return parser.wrong();
            }
            Ok((name, title.to_owned(), Function { params: vec![], body }))
        };
        let (name, title, program) = match add() {
            Ok(guide) => guide,
            // For trying many files at once.
            Err(error) if std::env::var_os("SKIP_UNKNOWN").is_some() => {
                println!("Skipped {}: {error:#}", file.display());
                continue;
            }
            Err(error) => return Err(error.context(file.display().to_string())),
        };
        let entry = image.function(&program, true)?;
        image.module(&name, &title, entry);
        println!("{name}: {title}");
    }
    std::fs::write(&bin, image.write())?;
    Ok(())
}
