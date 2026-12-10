use std::fmt::Write;
use std::num::NonZeroU32;

const MAX_DEPTH: usize = 256;
const MAX_FORMATTED_BYTES: usize = 24 * 1024 * 1024;
const INDENT: &str = match std::str::from_utf8(&[b' '; MAX_DEPTH * 2]) {
    Ok(spaces) => spaces,
    Err(_) => unreachable!(),
};

#[derive(Clone, Copy)]
pub enum Operation {
    Format,
    Compact,
    Escape,
    Unescape,
}

pub fn transform(input: &str, operation: Operation) -> Result<String, Diagnostic> {
    match operation {
        Operation::Format | Operation::Compact => {
            let pretty = matches!(operation, Operation::Format);
            let capacity = if pretty {
                input.len().min(MAX_FORMATTED_BYTES)
            } else {
                input.len()
            };
            let output = TextOutput {
                source: input,
                text: String::with_capacity(capacity),
                pretty,
            };
            Ok(parse(input, output)?.text)
        }
        Operation::Escape => {
            serde_json::to_string(input).map_err(|_| Diagnostic::plain("无法转义这段文本"))
        }
        Operation::Unescape => {
            let source = input.trim_start_matches('\u{feff}');
            serde_json::from_str::<String>(source).map_err(|error| {
                let line_start = source
                    .split_inclusive('\n')
                    .take(error.line().saturating_sub(1))
                    .map(str::len)
                    .sum::<usize>();
                let offset = if error.is_eof() {
                    source.len()
                } else {
                    (line_start + error.column().saturating_sub(1)).min(source.len())
                };
                Diagnostic::syntax(
                    input,
                    input.len() - source.len() + offset,
                    "请输入完整的 JSON 字符串字面量（含双引号）",
                )
            })
        }
    }
}

pub struct Tree {
    input: String,
    nodes: Vec<Node>,
}

impl Tree {
    pub fn parse(input: String) -> Result<Self, Diagnostic> {
        // Each node occupies at least one input byte, so a single length check
        // lets the tree store compact byte offsets and node indices.
        if u32::try_from(input.len()).is_err() {
            return Err(Diagnostic::plain("文本过大，无法构建树视图"));
        }
        let nodes = parse(&input, TreeOutput { nodes: Vec::new() })?.nodes;
        Ok(Self { input, nodes })
    }

    pub fn root(&self) -> usize {
        0
    }

    pub fn source(&self) -> &str {
        &self.input
    }

    pub fn label(&self, node: usize) -> String {
        let record = &self.nodes[node];
        let mut label = String::new();
        if record.key.end != 0 {
            push_preview(&mut label, record.key.slice(&self.input));
            label.push_str(": ");
        } else if node != self.root() {
            let _ = write!(label, "[{}]: ", record.key.start);
        }
        match record.value {
            NodeValue::Object(0) => label.push_str("{}"),
            NodeValue::Object(count) => {
                let _ = write!(label, "{{…}} {count} 项");
            }
            NodeValue::Array(0) => label.push_str("[]"),
            NodeValue::Array(count) => {
                let _ = write!(label, "[…] {count} 项");
            }
            NodeValue::Scalar(span) => push_preview(&mut label, span.slice(&self.input)),
        }
        label
    }

    pub fn first_child(&self, node: usize) -> Option<usize> {
        self.nodes[node]
            .first_child
            .map(|index| index.get() as usize)
    }

    pub fn next_sibling(&self, node: usize) -> Option<usize> {
        self.nodes[node]
            .next_sibling
            .map(|index| index.get() as usize)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

fn push_preview(output: &mut String, text: &str) {
    if let Some((end, _)) = text.char_indices().nth(88) {
        output.push_str(&text[..end]);
        output.push('…');
    } else {
        output.push_str(text);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Object,
    Array,
    Scalar,
}

#[derive(Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
}

impl Span {
    fn slice(self, input: &str) -> &str {
        &input[self.start..self.end]
    }
}

struct Child<Marker> {
    parent: Marker,
    previous: Option<Marker>,
    index: usize,
    key: Option<Span>,
}

trait Output {
    type Marker: Copy;

    fn value(
        &mut self,
        kind: Kind,
        span: Span,
        child: Option<Child<Self::Marker>>,
        depth: usize,
    ) -> Result<Self::Marker, ParseError>;

    fn close(
        &mut self,
        kind: Kind,
        count: usize,
        depth: usize,
        marker: Self::Marker,
    ) -> Result<(), ParseError>;
}

#[derive(Clone, Copy)]
pub enum TokenKind {
    Key,
    String,
    Number,
    Literal,
}

pub fn visit_tokens(
    input: &str,
    visit: impl FnMut(TokenKind, std::ops::Range<usize>),
) -> Result<(), Diagnostic> {
    struct Tokens<'a, F> {
        input: &'a str,
        visit: F,
    }

    impl<F: FnMut(TokenKind, std::ops::Range<usize>)> Output for Tokens<'_, F> {
        type Marker = ();

        fn value(
            &mut self,
            kind: Kind,
            span: Span,
            child: Option<Child<()>>,
            _: usize,
        ) -> Result<(), ParseError> {
            if let Some(key) = child.and_then(|child| child.key) {
                (self.visit)(TokenKind::Key, key.start..key.end);
            }
            if kind == Kind::Scalar {
                let token = match self.input.as_bytes()[span.start] {
                    b'"' => TokenKind::String,
                    b'-' | b'0'..=b'9' => TokenKind::Number,
                    _ => TokenKind::Literal,
                };
                (self.visit)(token, span.start..span.end);
            }
            Ok(())
        }

        fn close(&mut self, _: Kind, _: usize, _: usize, _: ()) -> Result<(), ParseError> {
            Ok(())
        }
    }

    parse(input, Tokens { input, visit }).map(|_| ())
}

struct TextOutput<'a> {
    source: &'a str,
    text: String,
    pretty: bool,
}

impl TextOutput<'_> {
    fn indent(&mut self, depth: usize) {
        self.text.push('\n');
        self.text.push_str(&INDENT[..depth * 2]);
    }

    fn reserve_formatted(&mut self, additional: usize) -> Result<(), ParseError> {
        let needed = self.text.len() + additional;
        if needed > MAX_FORMATTED_BYTES {
            return Err(ParseError::FormattedOutputTooLarge);
        }
        if needed > self.text.capacity() {
            let capacity = (self.text.capacity() * 2)
                .min(MAX_FORMATTED_BYTES)
                .max(needed);
            self.text.reserve_exact(capacity - self.text.len());
        }
        Ok(())
    }
}

impl Output for TextOutput<'_> {
    type Marker = ();

    fn value(
        &mut self,
        _: Kind,
        span: Span,
        child: Option<Child<()>>,
        depth: usize,
    ) -> Result<(), ParseError> {
        let token = span.slice(self.source);
        if self.pretty {
            let prefix = child.as_ref().map_or(0, |child| {
                let key = child.key.map_or(0, |key| key.end - key.start + 2);
                usize::from(child.index != 0) + depth * 2 + 1 + key
            });
            self.reserve_formatted(prefix + token.len())?;
        }
        if let Some(child) = child {
            if child.index != 0 {
                self.text.push(',');
            }
            if self.pretty {
                self.indent(depth);
            }
            if let Some(key) = child.key {
                self.text.push_str(key.slice(self.source));
                self.text.push(':');
                if self.pretty {
                    self.text.push(' ');
                }
            }
        }
        self.text.push_str(token);
        Ok(())
    }

    fn close(&mut self, kind: Kind, count: usize, depth: usize, _: ()) -> Result<(), ParseError> {
        if self.pretty {
            let indent = usize::from(count != 0) * (depth * 2 + 1);
            self.reserve_formatted(indent + 1)?;
            if count != 0 {
                self.indent(depth);
            }
        }
        self.text.push(if kind == Kind::Object { '}' } else { ']' });
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct SmallSpan {
    start: u32,
    end: u32,
}

impl SmallSpan {
    fn slice(self, input: &str) -> &str {
        &input[self.start as usize..self.end as usize]
    }
}

impl From<Span> for SmallSpan {
    fn from(span: Span) -> Self {
        Self {
            start: span.start as u32,
            end: span.end as u32,
        }
    }
}

enum NodeValue {
    Object(u32),
    Array(u32),
    Scalar(SmallSpan),
}

struct Node {
    // A zero end offset marks the root or an array entry. For array entries,
    // start holds the ordinal. Object keys always have an end offset above zero.
    key: SmallSpan,
    value: NodeValue,
    first_child: Option<NonZeroU32>,
    next_sibling: Option<NonZeroU32>,
}

struct TreeOutput {
    nodes: Vec<Node>,
}

impl Output for TreeOutput {
    type Marker = usize;

    fn value(
        &mut self,
        kind: Kind,
        span: Span,
        child: Option<Child<usize>>,
        _: usize,
    ) -> Result<usize, ParseError> {
        let index = self.nodes.len();
        let mut key = SmallSpan { start: 0, end: 0 };
        if let Some(child) = child {
            key = child.key.map_or(
                SmallSpan {
                    start: child.index as u32,
                    end: 0,
                },
                SmallSpan::from,
            );
            let link = NonZeroU32::new(index as u32);
            if let Some(previous) = child.previous {
                self.nodes[previous].next_sibling = link;
            } else {
                self.nodes[child.parent].first_child = link;
            }
        }
        let value = match kind {
            Kind::Object => NodeValue::Object(0),
            Kind::Array => NodeValue::Array(0),
            Kind::Scalar => NodeValue::Scalar(span.into()),
        };
        self.nodes.push(Node {
            key,
            value,
            first_child: None,
            next_sibling: None,
        });
        Ok(index)
    }

    fn close(
        &mut self,
        kind: Kind,
        count: usize,
        _: usize,
        marker: usize,
    ) -> Result<(), ParseError> {
        let count = count as u32;
        self.nodes[marker].value = if kind == Kind::Object {
            NodeValue::Object(count)
        } else {
            NodeValue::Array(count)
        };
        Ok(())
    }
}

enum ParseError {
    Syntax {
        offset: usize,
        message: &'static str,
    },
    FormattedOutputTooLarge,
}

#[derive(Debug, Clone, Copy)]
pub struct Location {
    pub line: usize,
    pub utf16_column: usize,
    pub utf16_length: usize,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub message: String,
    pub location: Option<Location>,
    pub excerpt: String,
}

impl Diagnostic {
    pub fn plain(message: &str) -> Self {
        Self {
            message: message.into(),
            location: None,
            excerpt: String::new(),
        }
    }

    fn syntax(input: &str, mut offset: usize, message: &str) -> Self {
        while !input.is_char_boundary(offset) {
            offset -= 1;
        }
        let prefix = &input[..offset];
        // RichEdit and standard EDIT can expose CR, CRLF or LF through WM_GETTEXT.
        let bytes = prefix.as_bytes();
        let mut line = 1;
        let mut start = 0;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\r' || (b == b'\n' && (i == 0 || bytes[i - 1] != b'\r')) {
                line += 1;
            }
            if matches!(b, b'\n' | b'\r') {
                start = i + 1;
            }
        }
        let before = &input[start..offset];
        let after = &input[offset..];
        let column = before.chars().count() + 1;
        let left = before.char_indices().rev().nth(35).map_or(0, |(i, _)| i);
        let mut excerpt = String::from(if left > 0 { "…" } else { "" });
        excerpt.push_str(&before[left..]);
        let mut chars = after.chars();
        let at = chars.next();
        excerpt.push('⟦');
        match at {
            None => excerpt.push_str("文本末尾"),
            Some('\r' | '\n') => excerpt.push_str("换行"),
            Some('\t') => excerpt.push_str("制表符"),
            Some(ch) => excerpt.push(ch),
        }
        excerpt.push('⟧');
        if !matches!(at, Some('\r' | '\n')) {
            let mut tail = chars.take_while(|c| !matches!(c, '\r' | '\n'));
            excerpt.extend(tail.by_ref().take(36));
            if tail.next().is_some() {
                excerpt.push('…');
            }
        }
        Self {
            message: format!("{message}（第 {line} 行，第 {column} 列）"),
            location: Some(Location {
                line,
                utf16_column: before.encode_utf16().count(),
                utf16_length: at.map_or(0, char::len_utf16),
            }),
            excerpt,
        }
    }
}

impl ParseError {
    fn describe(self, input: &str) -> Diagnostic {
        match self {
            Self::Syntax { offset, message } => Diagnostic::syntax(input, offset, message),
            Self::FormattedOutputTooLarge => {
                Diagnostic::plain("格式化结果超过 24 MiB，请改用压缩或树视图。")
            }
        }
    }
}

struct Parser<'a, S> {
    input: &'a [u8],
    offset: usize,
    output: S,
}

fn parse<S: Output>(input: &str, output: S) -> Result<S, Diagnostic> {
    let parser = Parser {
        input: input.as_bytes(),
        offset: if input.starts_with('\u{feff}') { 3 } else { 0 },
        output,
    };
    parser.document().map_err(|error| error.describe(input))
}

impl<S: Output> Parser<'_, S> {
    fn document(mut self) -> Result<S, ParseError> {
        self.value(None, 0)?;
        self.space();
        if self.offset != self.input.len() {
            return Err(self.error("JSON 值后有多余字符"));
        }
        Ok(self.output)
    }

    fn value(
        &mut self,
        child: Option<Child<S::Marker>>,
        depth: usize,
    ) -> Result<S::Marker, ParseError> {
        self.space();
        let start = self.offset;
        let kind = match self.peek() {
            Some(b'{') => Kind::Object,
            Some(b'[') => Kind::Array,
            Some(b'"') => {
                self.string()?;
                Kind::Scalar
            }
            Some(b'-' | b'0'..=b'9') => {
                self.number()?;
                Kind::Scalar
            }
            Some(b't') => {
                self.literal(b"true")?;
                Kind::Scalar
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Kind::Scalar
            }
            Some(b'n') => {
                self.literal(b"null")?;
                Kind::Scalar
            }
            Some(_) => return Err(self.error("此处应为 JSON 值")),
            None => return Err(self.error("文本结束，此处应为 JSON 值")),
        };

        if kind != Kind::Scalar {
            if depth == MAX_DEPTH {
                return Err(self.error("JSON 嵌套超过 256 层"));
            }
            self.offset += 1;
        }
        let span = Span {
            start,
            end: self.offset,
        };
        let marker = self.output.value(kind, span, child, depth)?;
        if kind != Kind::Scalar {
            let count = self.container(kind, marker, depth + 1)?;
            self.output.close(kind, count, depth, marker)?;
        }
        Ok(marker)
    }

    fn container(
        &mut self,
        kind: Kind,
        parent: S::Marker,
        depth: usize,
    ) -> Result<usize, ParseError> {
        let object = kind == Kind::Object;
        let close = if object { b'}' } else { b']' };
        self.space();
        if self.consume(close) {
            return Ok(0);
        }
        let mut previous = None;
        let mut index = 0;
        loop {
            let key = if object {
                if self.peek() != Some(b'"') {
                    return Err(self.error("对象的键必须用双引号包围"));
                }
                let key = self.string()?;
                self.space();
                if !self.consume(b':') {
                    return Err(self.error("对象的键后缺少冒号"));
                }
                Some(key)
            } else {
                None
            };
            previous = Some(self.value(
                Some(Child {
                    parent,
                    previous,
                    index,
                    key,
                }),
                depth,
            )?);
            index += 1;
            self.space();
            if self.consume(close) {
                return Ok(index);
            }
            if !self.consume(b',') {
                let message = if object {
                    "此处应为逗号或右花括号"
                } else {
                    "此处应为逗号或右方括号"
                };
                return Err(self.error(message));
            }
            self.space();
        }
    }

    fn string(&mut self) -> Result<Span, ParseError> {
        let start = self.offset;
        self.offset += 1;
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    self.offset += 1;
                    return Ok(Span {
                        start,
                        end: self.offset,
                    });
                }
                b'\\' => {
                    self.offset += 1;
                    self.escape()?;
                }
                0..=0x1f => return Err(self.error("字符串内有未转义的控制字符")),
                _ => self.offset += 1,
            }
        }
        Err(self.error("字符串缺少结束双引号"))
    }

    fn escape(&mut self) -> Result<(), ParseError> {
        match self.peek() {
            Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.offset += 1,
            Some(b'u') => {
                self.offset += 1;
                for _ in 0..4 {
                    if !matches!(self.peek(), Some(b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F')) {
                        return Err(self.error("Unicode 转义需要四位十六进制数字"));
                    }
                    self.offset += 1;
                }
            }
            _ => return Err(self.error("无效的字符串转义")),
        }
        Ok(())
    }

    fn number(&mut self) -> Result<(), ParseError> {
        self.consume(b'-');
        if self.consume(b'0') {
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("数字不能有前导零"));
            }
        } else {
            self.digits("此处应为数字")?;
        }
        if self.consume(b'.') {
            self.digits("小数点后应为数字")?;
        }
        if self.consume(b'e') || self.consume(b'E') {
            if !self.consume(b'+') {
                self.consume(b'-');
            }
            self.digits("指数部分缺少数字")?;
        }
        Ok(())
    }

    fn digits(&mut self, missing: &'static str) -> Result<(), ParseError> {
        let start = self.offset;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.offset += 1;
        }
        if start == self.offset {
            return Err(self.error(missing));
        }
        Ok(())
    }

    fn literal(&mut self, expected: &[u8]) -> Result<(), ParseError> {
        for byte in expected {
            if !self.consume(*byte) {
                return Err(self.error("无效的 JSON 字面量"));
            }
        }
        Ok(())
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.offset += 1;
        }
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.offset).copied()
    }

    fn error(&self, message: &'static str) -> ParseError {
        ParseError::Syntax {
            offset: self.offset,
            message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_order_duplicate_keys_and_exact_tokens() {
        let input = r#" { "z" : 12345678909876543210987654321, "a" : "\u4e2d\/", "z" : -0.00e+10, "b" : [ true, null, {}, [] ] } "#;
        let compact = r#"{"z":12345678909876543210987654321,"a":"\u4e2d\/","z":-0.00e+10,"b":[true,null,{},[]]}"#;
        let pretty = r#"{
  "z": 12345678909876543210987654321,
  "a": "\u4e2d\/",
  "z": -0.00e+10,
  "b": [
    true,
    null,
    {},
    []
  ]
}"#;
        assert_eq!(transform(input, Operation::Compact).unwrap(), compact);
        assert_eq!(transform(input, Operation::Format).unwrap(), pretty);
    }

    #[test]
    fn rejects_invalid_json_and_reports_location() {
        for input in [
            "",
            "[1,]",
            "{\"a\": 1,}",
            "{a:1}",
            "{\"a\" 1}",
            "{\"a\": [}",
            "01",
            "-01",
            "1.",
            "1e+",
            "[1 2]",
            "true false",
            "trux",
            "\"text\n\"",
            r#""\q""#,
            r#""\u000中""#,
        ] {
            assert!(transform(input, Operation::Compact).is_err(), "{input}");
            assert!(Tree::parse(input.to_owned()).is_err(), "{input}");
        }
        let error = transform("{\n\"中\" 0}", Operation::Format).unwrap_err();
        assert!(error.message.contains("第 2 行，第 5 列"));
    }

    #[test]
    fn locates_errors_in_native_edit_coordinates() {
        for eol in ["\n", "\r", "\r\n"] {
            let input = format!("{{{eol}  \"😀中\": trux}}");
            let error = transform(&input, Operation::Format).unwrap_err();
            let location = error.location.unwrap();
            assert_eq!(
                (location.line, location.utf16_column, location.utf16_length),
                (2, 12, 1)
            );
            assert!(error.message.contains("第 2 行，第 12 列"));
            assert!(error.excerpt.contains("tru⟦x⟧"));
        }
        let error = transform("[", Operation::Format).unwrap_err();
        assert_eq!(error.location.unwrap().utf16_length, 0);
        assert!(error.excerpt.contains("文本末尾"));
    }

    #[test]
    fn round_trips_strings() {
        let input = "中🎉\t\r\n\0\"\\/";
        let escaped = transform(input, Operation::Escape).unwrap();
        assert_eq!(transform(&escaped, Operation::Unescape).unwrap(), input);
        assert!(transform("{}", Operation::Unescape).is_err());
    }

    #[test]
    fn tree_preserves_structure_and_sibling_order() {
        let tree = Tree::parse(r#"{"a":[1,{"a":null}],"a":false,"空":[]}"#.to_owned()).unwrap();
        let root = tree.root();
        assert_eq!(tree.label(root), "{…} 3 项");
        let array = tree.first_child(root).unwrap();
        assert_eq!(tree.label(array), "\"a\": […] 2 项");
        let one = tree.first_child(array).unwrap();
        assert_eq!(tree.label(one), "[0]: 1");
        assert!(tree.first_child(one).is_none());
        let object = tree.next_sibling(one).unwrap();
        assert_eq!(tree.label(object), "[1]: {…} 1 项");
        assert_eq!(tree.label(tree.first_child(object).unwrap()), "\"a\": null");
        assert!(tree.next_sibling(object).is_none());
        let duplicate = tree.next_sibling(array).unwrap();
        assert_eq!(tree.label(duplicate), "\"a\": false");
        let empty = tree.next_sibling(duplicate).unwrap();
        assert_eq!(tree.label(empty), "\"空\": []");
        assert!(tree.first_child(empty).is_none());
        assert_eq!(tree.node_count(), 7);
    }

    #[test]
    fn bounds_nesting_and_truncates_multibyte_previews() {
        let deep = format!("{}0{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert_eq!(transform(&deep, Operation::Compact).unwrap(), deep);
        let too_deep = format!("[{deep}]");
        assert!(transform(&too_deep, Operation::Format).is_err());
        assert!(Tree::parse(too_deep).is_err());

        let tree = Tree::parse(format!("\"{}\"", "🌿".repeat(100))).unwrap();
        assert_eq!(tree.label(tree.root()).chars().count(), 89);
        assert!(tree.label(tree.root()).ends_with('…'));
    }

    #[test]
    fn bounds_formatting_output_without_restricting_compact_output() {
        let input = format!(
            "{}0{}",
            "[".repeat(128) + &"0,".repeat(100_000),
            "]".repeat(128)
        );
        let error = transform(&input, Operation::Format).unwrap_err();
        assert!(error.message.contains("24 MiB"));
        assert_eq!(transform(&input, Operation::Compact).unwrap(), input);
    }
}
