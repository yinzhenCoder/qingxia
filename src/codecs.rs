use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::json::{self, Operation};

pub fn encode_url(input: &str, form: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut output = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_')
            || byte == if form { b'*' } else { b'~' }
        {
            output.push(char::from(byte));
        } else if form && byte == b' ' {
            output.push('+');
        } else {
            output.push('%');
            output.push(char::from(HEX[(byte >> 4) as usize]));
            output.push(char::from(HEX[(byte & 15) as usize]));
        }
    }
    output
}

pub fn decode_url(input: &str, form: bool) -> Result<String, &'static str> {
    let mut decoded = Vec::with_capacity(input.len());
    let mut bytes = input.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'%' => {
                let digit = |byte| char::from(byte).to_digit(16);
                match (bytes.next().and_then(digit), bytes.next().and_then(digit)) {
                    (Some(high), Some(low)) => (high * 16 + low) as u8,
                    _ => return Err("无效的百分号编码。每个 % 后必须有两位十六进制数字。"),
                }
            }
            b'+' if form => b' ',
            _ => byte,
        });
    }
    decode_text(decoded)
}

pub fn encode_base64(input: &str, url_safe: bool) -> String {
    if url_safe { URL_SAFE_NO_PAD } else { STANDARD }.encode(input)
}

pub fn decode_base64(input: &str, url_safe: bool) -> Result<String, &'static str> {
    let encoded: Vec<_> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let padded = encoded.last() == Some(&b'=');
    let engine = match (url_safe, padded) {
        (true, true) => URL_SAFE,
        (true, false) => URL_SAFE_NO_PAD,
        (false, true) => STANDARD,
        (false, false) => STANDARD_NO_PAD,
    };
    let decoded = engine
        .decode(encoded)
        .map_err(|_| "Base64 格式无效，请检查字符、补位和所选变体。")?;
    decode_text(decoded)
}

fn decode_text(bytes: Vec<u8>) -> Result<String, &'static str> {
    let text = String::from_utf8(bytes).map_err(|_| "解码结果不是有效的 UTF-8 文本。")?;
    if text.contains('\0') {
        return Err("解码结果包含空字符，无法在文本框中显示。");
    }
    Ok(text)
}

pub fn decode_jwt(token: &str) -> Result<(String, String), String> {
    let mut segments = token.trim().split('.');
    let parts = (
        segments.next(),
        segments.next(),
        segments.next(),
        segments.next(),
    );
    let (Some(header), Some(payload), Some(signature), None) = parts else {
        return Err("请输入三段式 JWT。加密的 JWE 无法在此解码。".into());
    };
    let decode_field = |encoded, name| {
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| format!("{name} 的 Base64 URL 安全编码无效。"))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| format!("{name} 不是 UTF-8 文本。"))?;
        jwt_object(text, name, Operation::Format)
    };
    let header = decode_field(header, "Header")?;
    let payload = decode_field(payload, "Payload")?;
    URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| "JWT 签名段的 Base64 URL 安全编码无效。")?;
    Ok((header, payload))
}

pub fn encode_jwt(payload: &str, secret: &str) -> Result<String, String> {
    const HEADER: &str = r#"{"alg":"HS256","typ":"JWT"}"#;
    let payload = jwt_object(payload, "Payload", Operation::Compact)?;
    if secret.len() < 32 {
        return Err("HS256 密钥至少需要 32 个 UTF-8 字节。".into());
    }
    let mut token = URL_SAFE_NO_PAD.encode(HEADER);
    token.push('.');
    URL_SAFE_NO_PAD.encode_string(payload, &mut token);
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(token.as_bytes());
    token.push('.');
    URL_SAFE_NO_PAD.encode_string(mac.finalize().into_bytes(), &mut token);
    Ok(token)
}

fn jwt_object(input: &str, name: &str, operation: Operation) -> Result<String, String> {
    let output = json::transform(input, operation).map_err(|error| {
        if let Some(location) = error.location {
            format!(
                "{name} 第 {} 行、第 {} 列：{}",
                location.line, location.utf16_column, error.message
            )
        } else {
            format!("{name}：{}", error.message)
        }
    })?;
    if !output.starts_with('{') {
        return Err(format!("{name} 必须是 JSON 对象。"));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_distinguishes_component_and_form_spaces_and_punctuation() {
        let text = "中文 +/*~";
        let component = "%E4%B8%AD%E6%96%87%20%2B%2F%2A~";
        let form = "%E4%B8%AD%E6%96%87+%2B%2F*%7E";
        assert_eq!(encode_url(text, false), component);
        assert_eq!(encode_url(text, true), form);
        assert_eq!(decode_url(&component.to_lowercase(), false).unwrap(), text);
        assert_eq!(decode_url(form, true).unwrap(), text);
        assert_eq!(decode_url("a+b%2520", false).unwrap(), "a+b%20");
        for invalid in ["%", "%a", "%XZ", "%FF", "%00"] {
            assert!(decode_url(invalid, false).is_err(), "{invalid}");
        }
    }

    #[test]
    fn base64_accepts_only_matching_alphabets_and_complete_padding() {
        assert_eq!(encode_base64("你好🙂", false), "5L2g5aW98J+Zgg==");
        assert_eq!(encode_base64("你好🙂", true), "5L2g5aW98J-Zgg");
        assert_eq!(
            decode_base64("5L2g\r\n5aW98J+Zgg", false).unwrap(),
            "你好🙂"
        );
        assert_eq!(decode_base64("5L2g5aW98J-Zgg==", true).unwrap(), "你好🙂");
        assert_eq!(decode_base64("Zg==", false).unwrap(), "f");
        assert_eq!(decode_base64("Zg", true).unwrap(), "f");
        for invalid in ["Zg=", "Zg===", "5L2g5aW98J-Zgg", "/w==", "AA=="] {
            assert!(decode_base64(invalid, false).is_err(), "{invalid}");
        }
    }

    #[test]
    fn jwt_signs_compact_json_and_preserves_large_integers() {
        // Cross-checked with Node's createHmac.
        let expected = concat!(
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.",
            "eyJzdWIiOiLovbvljKMiLCJuIjo5MDA3MTk5MjU0NzQwOTkzfQ.",
            "xZQebuYZexgvzEvuJ3Csl45CERIv5fo9HFzfIbrN6kc",
        );
        let secret = "0123456789abcdef0123456789abcdef";
        let token = encode_jwt(r#"{ "sub": "轻匣", "n": 9007199254740993 }"#, secret).unwrap();
        assert_eq!(token, expected);
        let (header, payload) = decode_jwt(&format!("\n{token}\r\n")).unwrap();
        assert!(header.contains(r#""alg": "HS256""#));
        assert!(payload.contains(r#""n": 9007199254740993"#));
        assert!(encode_jwt("[]", secret).is_err());
        assert!(encode_jwt("{}", "短密钥").is_err());
    }

    #[test]
    fn jwt_decode_rejects_malformed_sections_without_requiring_a_key() {
        assert!(decode_jwt("eyJhbGciOiJub25lIn0.e30.").is_ok());
        for invalid in ["a.b", "a.b.c.d.e", "e30.W10.", "e30.e30.!", "e30=.e30."] {
            assert!(decode_jwt(invalid).is_err(), "{invalid}");
        }
    }
}
