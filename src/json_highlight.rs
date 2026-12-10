use crate::json::{self, TokenKind};
use std::fmt::Write;

pub fn rtf(json: &str) -> Option<String> {
    if json.is_empty() {
        return None;
    }
    let mut document = String::from(concat!(
        r"{\rtf1\ansi\uc1\deff0{\fonttbl{\f0\fmodern Consolas;}}",
        r"{\colortbl;\red24\green39\blue54;\red32\green74\blue135;",
        r"\red138\green39\blue62;\red29\green107\blue70;\red105\green54\blue132;}",
        r"\f0\fs22\cf1 "
    ));
    let mut offset = 0;
    json::visit_tokens(json, |kind, span| {
        append_text(&mut document, &json[offset..span.start]);
        let color = match kind {
            TokenKind::Key => r"\cf2 ",
            TokenKind::String => r"\cf3 ",
            TokenKind::Number => r"\cf4 ",
            TokenKind::Literal => r"\cf5 ",
        };
        document.push_str(color);
        append_text(&mut document, &json[span.clone()]);
        document.push_str(r"\cf1 ");
        offset = span.end;
    })
    .ok()?;
    append_text(&mut document, &json[offset..]);
    document.push('}');
    Some(document)
}

fn append_text(document: &mut String, text: &str) {
    for unit in text.encode_utf16() {
        match unit {
            10 => document.push_str(r"\par "),
            9 => document.push_str(r"\tab "),
            92 | 123 | 125 => {
                document.push('\\');
                document.push(unit as u8 as char);
            }
            32..=126 => document.push(unit as u8 as char),
            _ => {
                let _ = write!(document, r"\u{}?", unit as i16);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_tokens_and_escapes_rtf_without_altering_json() {
        let json = "{\n  \"a\": [\"轻😀{}\\\\\", -1.2e+4, true, null]\n}";
        let rendered = rtf(json).unwrap();
        assert!(rendered.contains(r#"\{\par   \cf2 "a"\cf1 : ["#));
        assert!(rendered.contains(r#"\cf3 "\u-28805?\u-10179?\u-8704?\{\}\\\\"\cf1 "#));
        assert!(rendered.contains(r"\cf4 -1.2e+4\cf1 "));
        assert!(rendered.contains(r"\cf5 true\cf1 , \cf5 null\cf1 "));
        assert!(rtf("{broken}").is_none());
    }
}
