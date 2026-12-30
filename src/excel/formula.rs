//! 公式搬到別列時，改寫裡面的儲存格位置。

use super::{column_name, parse_cell};

/// 先平移 (`dx`, `dy`) 還原共用公式，再用 `map_row` 換成新的列號。
/// 只處理引用同一張工作表儲存格的公式；引用其他工作表、名稱、整欄的回傳 `None`。
pub fn relocate(
    formula: &str,
    dx: i64,
    dy: i64,
    map_row: impl Fn(u32, bool) -> Option<u32>,
) -> Option<String> {
    let mut output = String::new();
    let mut rest = formula;
    while let Some(c) = rest.chars().next() {
        let length = match c {
            // 字串，裡面的引號會重複兩次，拆成兩段處理結果相同
            '"' => rest[1..].find('"')? + 2,
            '\'' | '!' | '[' | '#' | '@' => return None,
            '0'..='9' | '.' => number_length(rest),
            c if is_word(c) => rest.find(|c| !is_word(c)).unwrap_or(rest.len()),
            c => c.len_utf8(),
        };
        let (token, next) = rest.split_at(length);
        let in_range = output.ends_with(':') || next.starts_with(':');
        if c.is_ascii_digit() || c == '.' {
            // 1:3 這種整列引用
            if in_range {
                return None;
            }
            output += token;
        } else if is_word(c) {
            if next.starts_with('(') || matches!(token, "TRUE" | "FALSE") {
                output += token;
            } else {
                output += &move_cell(token, dx, dy, |row| map_row(row, in_range))?;
            }
        } else {
            output += token;
        }
        rest = next;
    }
    Some(output)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '\\' | '?')
}

fn number_length(text: &str) -> usize {
    let digits = |s: &str| {
        s.find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(s.len())
    };
    let length = digits(text);
    let Some(exponent) = text[length..].strip_prefix(['E', 'e']) else {
        return length;
    };
    let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    match digits(unsigned) {
        0 => length,
        n => length + 1 + (exponent.len() - unsigned.len()) + n,
    }
}

fn move_cell(
    token: &str,
    dx: i64,
    dy: i64,
    map_row: impl Fn(u32) -> Option<u32>,
) -> Option<String> {
    let (column, row) = parse_cell(token)?;
    let fixed_column = token.starts_with('$');
    let fixed_row = token[1..].contains('$');
    let shift = |value: u32, by: i64, fixed: bool, max: i64| {
        let moved = i64::from(value) + if fixed { 0 } else { by };
        (1..=max).contains(&moved).then_some(moved as u32)
    };
    let column = shift(column, dx, fixed_column, 16_384)?;
    let row = map_row(shift(row, dy, fixed_row, 1_048_576)?)?;
    let mark = |fixed| if fixed { "$" } else { "" };
    Some(format!(
        "{}{}{}{row}",
        mark(fixed_column),
        column_name(column),
        mark(fixed_row)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(formula: &str) -> Option<String> {
        relocate(formula, 0, 0, |row, _| Some(row + 10))
    }

    #[test]
    fn moves_references_only() {
        assert_eq!(
            moved("IF(A2>=1.5E+3,\"A2 \"\"B3\"\"\",SUM($B$2:C3)*2)&LOG10(D4)").unwrap(),
            "IF(A12>=1.5E+3,\"A2 \"\"B3\"\"\",SUM($B$12:C13)*2)&LOG10(D14)"
        );
        assert_eq!(moved("TRUE").unwrap(), "TRUE");
    }

    #[test]
    fn refuses_what_it_cannot_move() {
        for formula in [
            "Sheet2!A1",
            "'a b'!A1",
            "稅率*A1",
            "SUM(A:A)",
            "SUM(1:3)",
            "T[x]",
            "#REF!+1",
        ] {
            assert_eq!(moved(formula), None, "{formula}");
        }
    }

    #[test]
    fn restores_shared_formula() {
        assert_eq!(
            relocate("A1+$B$1", 1, 2, |row, _| Some(row)).unwrap(),
            "B3+$B$1"
        );
        assert_eq!(relocate("A1", -1, 0, |row, _| Some(row)), None);
    }
}
