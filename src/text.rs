//! 純文字與 CSV：直接接在後面，編碼跟著第一份。

use encoding_rs::{BIG5, Encoding, UTF_8, UTF_16BE, UTF_16LE};

pub fn merge(first: &[u8], second: &[u8], is_csv: bool) -> Result<(Vec<u8>, Vec<String>), String> {
    let (text, mut encoding) = decode(first)?;
    let (mut addition, second_encoding) = decode(second)?;
    // 第一份只有英數字時看不出編碼，跟著第二份
    if first.is_ascii() && second_encoding == BIG5 {
        encoding = BIG5;
    }

    let mut notes = Vec::new();
    if is_csv {
        let header = first_record(&addition);
        let rest = &addition[header.len()..];
        if looks_like_header(header)
            && !rest.trim().is_empty()
            && header.trim_end() == first_record(&text).trim_end()
        {
            addition = rest.into();
            notes.push("標題列相同，只留第一份的".into());
        }
    }
    if !text.is_empty() && !text.ends_with('\n') && !addition.is_empty() {
        let sample = if text.contains('\n') {
            &text
        } else {
            &addition
        };
        let newline = if sample.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        addition.insert_str(0, newline);
    }

    let mut output = first.to_vec();
    output.extend(encode(&addition, encoding)?);
    if decode(&output)?.0 != text + &addition {
        return Err("合併後的內容讀不回來，已放棄".into());
    }
    Ok((output, notes))
}

fn decode(data: &[u8]) -> Result<(String, &'static Encoding), String> {
    let encoding = match Encoding::for_bom(data) {
        Some((encoding, _)) => encoding,
        None if std::str::from_utf8(data).is_ok() => UTF_8,
        None => BIG5,
    };
    let (text, _, has_errors) = encoding.decode(data);
    if has_errors {
        return Err("無法辨識文字編碼，請另存成 UTF-8 再試".into());
    }
    Ok((text.into_owned(), encoding))
}

fn encode(text: &str, encoding: &'static Encoding) -> Result<Vec<u8>, String> {
    if encoding == UTF_16LE {
        return Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect());
    }
    if encoding == UTF_16BE {
        return Ok(text.encode_utf16().flat_map(u16::to_be_bytes).collect());
    }
    let (bytes, _, has_errors) = encoding.encode(text);
    if has_errors {
        return Err("第二份有些字存不進第一份的 Big5 編碼，請把第一份另存成 UTF-8".into());
    }
    Ok(bytes.into_owned())
}

/// CSV 的第一筆（含換行）；引號裡的換行不算結束。
fn first_record(text: &str) -> &str {
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => return &text[..=i],
            _ => {}
        }
    }
    text
}

/// 有數字的列比較可能是資料，寧可重複也不要吃掉。
fn looks_like_header(record: &str) -> bool {
    !record.trim().is_empty()
        && record
            .split(',')
            .all(|field| field.trim().trim_matches('"').parse::<f64>().is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(first: &[u8], second: &[u8], is_csv: bool) -> Vec<u8> {
        merge(first, second, is_csv).unwrap().0
    }

    #[test]
    fn adds_missing_newline_and_drops_second_bom() {
        assert_eq!(
            merged("甲\r\n乙".as_bytes(), "\u{feff}丙".as_bytes(), false),
            "甲\r\n乙\r\n丙".as_bytes()
        );
        assert_eq!(merged(b"", b"a", false), b"a");
    }

    #[test]
    fn follows_encoding_of_first() {
        let big5 = |s: &str| BIG5.encode(s).0.into_owned();
        assert_eq!(
            merged(&big5("甲\n"), "乙".as_bytes(), false),
            big5("甲\n乙")
        );
        assert_eq!(
            merged("甲\n".as_bytes(), &big5("乙"), false),
            "甲\n乙".as_bytes()
        );
        assert_eq!(merged(b"a\n", &big5("乙"), false), big5("a\n乙"));
        assert_eq!(
            merged(b"\xFF\xFEa\0\n\0", b"b", false),
            b"\xFF\xFEa\0\n\0b\0"
        );
        assert!(merge(&big5("甲"), "😀".as_bytes(), false).is_err());
    }

    #[test]
    fn keeps_one_csv_header_but_never_drops_data() {
        assert_eq!(
            merged(b"n,\"q\nx\"\na,1\n", b"n,\"q\nx\"\nb,2\n", true),
            b"n,\"q\nx\"\na,1\nb,2\n"
        );
        assert_eq!(merged(b"a,1\n", b"a,1\nb,2\n", true), b"a,1\na,1\nb,2\n");
        assert_eq!(merged(b"n,q\n", b"n,q\n", true), b"n,q\nn,q\n");
        assert_eq!(merged(b"n,q\na\n", b"n,q\nb\n", false), b"n,q\na\nn,q\nb\n");
    }
}
