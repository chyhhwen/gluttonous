//! Excel：把第二份的列接在第一份同名工作表的最後一列下面。
//! 只在第一份的 XML 裡插入內容，原有的圖表、設定都不會動到。

mod formula;
mod styles;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use roxmltree::Node;

use crate::ooxml::{
    Package, RELATIONSHIPS, append_child, child, escape, parse, resolve_id, splice,
};
use styles::StyleMap;

pub const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const WORKSHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const MAX_ROW: u32 = 1_048_576;

/// 左、上、右、下，都從 1 起算
type Area = (u32, u32, u32, u32);

struct Sheet {
    name: String,
    part: String,
    /// 有內容的列，每列是「欄 → 文字」
    rows: BTreeMap<u32, BTreeMap<u32, Value>>,
    merges: Vec<Area>,
    /// 圖表、表格等物件佔到的最後一列
    objects_end: u32,
}

#[derive(PartialEq)]
struct Value {
    text: String,
    is_text: bool,
}

pub fn merge(first: &[u8], second: &[u8]) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut package = Package::open(first)?;
    let eaten = Package::open(second)?;
    if uses_1904(&package)? != uses_1904(&eaten)? {
        return Err("兩份的日期系統不同（1900／1904），接起來日期會錯".into());
    }
    let sheets = read_sheets(&package)?;
    let additions = read_sheets(&eaten)?;
    if has_chart_sheet(&eaten)? {
        return Err("第二個檔案有圖表工作表，接過去會遺失".into());
    }
    let styles = styles::merge(&mut package, &eaten)?;

    let expected = count_values(&sheets) + count_values(&additions);
    let mut skipped = 0;
    let mut notes = Vec::new();
    for sheet in additions.iter().filter(|s| !s.rows.is_empty()) {
        let source = eaten.text(&sheet.part)?;
        check_supported(sheet, source, &mut notes)?;
        let target = if let ([only], [_]) = (&sheets[..], &additions[..]) {
            Some(only)
        } else {
            sheets
                .iter()
                .find(|s| s.name.to_lowercase() == sheet.name.to_lowercase())
        };
        let header = target.map_or(0..=0, |t| same_header(t, sheet));
        if *header.end() > 0 {
            skipped += count_rows(sheet, &header);
            notes.push(format!("「{}」標題列相同，只留第一份的", sheet.name));
        }
        let plan = Plan::new(target, sheet, header);
        if plan.new_row(sheet.end()).is_none_or(|row| row > MAX_ROW) {
            return Err(format!("「{}」接起來超過 Excel 的列數上限", sheet.name));
        }
        let (rows, frozen) = copy_rows(&eaten, source, sheet, &plan, &styles)?;
        if frozen > 0 {
            notes.push(format!(
                "「{}」有 {frozen} 個公式引用了其他工作表或名稱，已改成計算結果",
                sheet.name
            ));
        }
        let merges: Vec<String> = sheet
            .merges
            .iter()
            .filter_map(|&(left, top, right, bottom)| {
                let (top, bottom) = (plan.new_row(top)?, plan.new_row(bottom)?);
                let range = format!("{}{top}:{}{bottom}", column_name(left), column_name(right));
                Some(format!("<mergeCell xmlns=\"{MAIN}\" ref=\"{range}\"/>"))
            })
            .collect();
        match target {
            Some(target) => append_rows(&mut package, target, &rows, &merges)?,
            None => add_sheet(&mut package, sheet, source, &rows, &merges, &styles)?,
        }
    }
    recalculate_on_open(&mut package)?;

    let output = package.save()?;
    let merged = read_sheets(&Package::open(&output)?)?;
    if count_values(&merged) + skipped != expected {
        return Err("合併後的儲存格數量不對，已放棄".into());
    }
    Ok((output, notes))
}

/// 第二份的列要搬到哪裡。
struct Plan {
    /// 第二份裡被略過的標題列，`0..=0` 表示沒有
    header: RangeInclusive<u32>,
    /// 標題列在第一份的起始列
    header_target: u32,
    /// 第二份開始搬的列
    start: u32,
    /// 搬到第一份的哪一列
    target: u32,
    /// 第二份的最後一列
    end: u32,
}

impl Plan {
    fn new(target: Option<&Sheet>, sheet: &Sheet, header: RangeInclusive<u32>) -> Self {
        // 新增的工作表保持原本的位置
        let start = match target {
            None => 1,
            Some(_) if *header.end() > 0 => header.end() + 1,
            Some(_) => sheet.start(),
        };
        Self {
            header_target: target.map_or(0, Sheet::start),
            header,
            start,
            target: target.map_or(1, |t| t.end() + 1),
            end: sheet.end(),
        }
    }

    fn new_row(&self, row: u32) -> Option<u32> {
        (self.start..=self.end)
            .contains(&row)
            .then(|| row - self.start + self.target)
    }

    /// 公式引用的列；被略過的標題列改指到第一份的標題列。
    fn referenced_row(&self, row: u32, in_range: bool) -> Option<u32> {
        if row >= self.start {
            Some(row - self.start + self.target).filter(|r| *r <= MAX_ROW)
        } else if !in_range && self.header.contains(&row) {
            Some(row - self.header.start() + self.header_target)
        } else {
            None
        }
    }
}

impl Sheet {
    fn start(&self) -> u32 {
        self.rows.keys().next().copied().unwrap_or(1)
    }

    /// 最後一列；只有格式的空白列不算，跨列合併與圖表佔到的列要算。
    fn end(&self) -> u32 {
        let last = self.rows.keys().next_back().copied().unwrap_or(0);
        self.merges
            .iter()
            .filter(|m| m.1 <= last)
            .map(|m| m.3)
            .fold(last.max(self.objects_end), u32::max)
    }
}

fn count_values(sheets: &[Sheet]) -> usize {
    sheets
        .iter()
        .flat_map(|s| s.rows.values())
        .map(BTreeMap::len)
        .sum()
}

fn count_rows(sheet: &Sheet, rows: &RangeInclusive<u32>) -> usize {
    sheet.rows.range(rows.clone()).map(|(_, r)| r.len()).sum()
}

/// 兩張表開頭相同的標題列（第二份的列號），沒有就回傳 `0..=0`。
/// 標題裡有數字時可能是資料，寧可重複也不要吃掉。
fn same_header(first: &Sheet, second: &Sheet) -> RangeInclusive<u32> {
    let none = 0..=0;
    let (Some(end), Some(first_end)) = (second.header_end(), first.header_end()) else {
        return none;
    };
    let height = end - second.start();
    let same = height == first_end - first.start()
        && (0..=height).all(|i| {
            first.rows.get(&(first.start() + i)) == second.rows.get(&(second.start() + i))
        });
    let all_text = second
        .rows
        .range(..=end)
        .all(|(_, row)| row.values().all(|v| v.is_text));
    let has_data = second.rows.keys().any(|row| *row > end);
    if same && all_text && has_data {
        second.start()..=end
    } else {
        none
    }
}

impl Sheet {
    /// 標題的最後一列：只有一格的大標題往下延伸，連同跨列合併的列。
    fn header_end(&self) -> Option<u32> {
        let is_wide = self.rows.values().any(|row| row.len() > 1);
        let mut rows = self.rows.iter();
        let mut end = *rows.find(|(_, row)| !is_wide || row.len() > 1)?.0;
        while let Some(area) = self.merges.iter().find(|m| m.1 <= end && m.3 > end) {
            end = area.3;
        }
        Some(end)
    }
}

fn uses_1904(package: &Package) -> Result<bool, String> {
    let doc = parse(package.text(&package.main_part()?)?)?;
    Ok(child(doc.root_element(), "workbookPr")
        .and_then(|n| n.attribute("date1904"))
        .is_some_and(|v| v == "1" || v == "true"))
}

fn has_chart_sheet(package: &Package) -> Result<bool, String> {
    let rels = package.relationships(&package.main_part()?)?;
    Ok(rels
        .iter()
        .any(|r| matches!(r.kind.as_str(), "chartsheet" | "dialogsheet")))
}

fn read_sheets(package: &Package) -> Result<Vec<Sheet>, String> {
    let main = package.main_part()?;
    let doc = parse(package.text(&main)?)?;
    let root = doc.root_element();
    if root.tag_name().namespace() != Some(MAIN) {
        return Err("不是一般的 Excel 活頁簿，請用 Excel 另存成 .xlsx 再試".into());
    }
    let rels = package.relationships(&main)?;
    let strings = match rels.iter().find(|r| r.kind == "sharedStrings") {
        Some(rel) => parse(package.text(&rel.target)?)?
            .root_element()
            .children()
            .filter(Node::is_element)
            .map(string_text)
            .collect(),
        None => Vec::new(),
    };
    let mut sheets = Vec::new();
    for node in child(root, "sheets").ok_or("找不到工作表")?.children() {
        let Some(name) = node.attribute("name") else {
            continue;
        };
        let rel = resolve_id(&rels, node).ok_or("找不到工作表")?;
        // 圖表工作表沒有儲存格
        if rel.kind == "worksheet" {
            sheets.push(read_sheet(package, name, &rel.target, &strings)?);
        }
    }
    if sheets.is_empty() {
        return Err("找不到工作表".into());
    }
    Ok(sheets)
}

fn read_sheet(
    package: &Package,
    name: &str,
    part: &str,
    strings: &[String],
) -> Result<Sheet, String> {
    let doc = parse(package.text(part)?)?;
    let root = doc.root_element();
    let mut rows = BTreeMap::new();
    for (row, node) in numbered_rows(root)? {
        let mut values = BTreeMap::new();
        for (column, cell) in numbered_cells(node)? {
            if let Some(value) = cell_value(cell, strings)? {
                values.insert(column, value);
            }
        }
        if !values.is_empty() {
            rows.insert(row, values);
        }
    }
    let merges = child(root, "mergeCells")
        .into_iter()
        .flat_map(|n| n.children())
        .filter_map(|n| parse_area(n.attribute("ref")?))
        .collect();

    let mut objects_end = 0;
    for rel in package.relationships(part)? {
        if rel.kind == "drawing" {
            let drawing = parse(package.text(&rel.target)?)?;
            let bottom = drawing
                .descendants()
                .filter(|n| matches!(n.tag_name().name(), "from" | "to"))
                .filter_map(|n| child(n, "row")?.text()?.trim().parse::<u32>().ok())
                .max();
            // 圖的列號從 0 起算
            objects_end = objects_end.max(bottom.map_or(0, |row| row + 1));
        } else if rel.kind == "table" {
            let table = parse(package.text(&rel.target)?)?;
            let area = table.root_element().attribute("ref").and_then(parse_area);
            objects_end = objects_end.max(area.map_or(0, |a| a.3));
        }
    }
    Ok(Sheet {
        name: name.into(),
        part: part.into(),
        rows,
        merges,
        objects_end,
    })
}

/// 列號可以省略，省略時是上一列加一。
fn numbered_rows<'a, 'i>(root: Node<'a, 'i>) -> Result<Vec<(u32, Node<'a, 'i>)>, String> {
    let data = child(root, "sheetData").ok_or("工作表沒有資料區")?;
    let mut previous = 0;
    data.children()
        .filter(Node::is_element)
        .map(|node| {
            previous = match node.attribute("r") {
                Some(r) => r.parse().map_err(|_| "列號不正確")?,
                None => previous + 1,
            };
            Ok((previous, node))
        })
        .collect()
}

fn numbered_cells<'a, 'i>(row: Node<'a, 'i>) -> Result<Vec<(u32, Node<'a, 'i>)>, String> {
    let mut previous = 0;
    row.children()
        .filter(|n| n.tag_name().name() == "c")
        .map(|node| {
            previous = match node.attribute("r") {
                Some(r) => parse_cell(r).ok_or("儲存格位置不正確")?.0,
                None => previous + 1,
            };
            Ok((previous, node))
        })
        .collect()
}

fn cell_value(cell: Node, strings: &[String]) -> Result<Option<Value>, String> {
    let kind = cell.attribute("t").unwrap_or("n");
    let raw = child(cell, "v").and_then(|n| n.text()).unwrap_or_default();
    let text = match kind {
        "s" => shared_string(raw, strings)?.clone(),
        "inlineStr" => child(cell, "is").map(string_text).unwrap_or_default(),
        _ => raw.into(),
    };
    let has_formula = child(cell, "f").is_some();
    Ok((!text.is_empty() || has_formula).then_some(Value {
        text,
        is_text: matches!(kind, "s" | "str" | "inlineStr") && !has_formula,
    }))
}

fn shared_string<'a, T>(index: &str, strings: &'a [T]) -> Result<&'a T, String> {
    index
        .trim()
        .parse::<usize>()
        .ok()
        .and_then(|i| strings.get(i))
        .ok_or_else(|| "找不到儲存格的文字".into())
}

/// 文字內容，不含注音。
fn string_text(node: Node) -> String {
    node.descendants()
        .filter(|n| n.tag_name().name() == "t")
        .filter(|n| !n.ancestors().any(|a| a.tag_name().name() == "rPh"))
        .filter_map(|n| n.text())
        .collect()
}

/// 帶不過去的東西：會遺失內容的直接擋下，只影響外觀或操作的列在提醒。
fn check_supported(sheet: &Sheet, source: &str, notes: &mut Vec<String>) -> Result<(), String> {
    let doc = parse(source)?;
    let root = doc.root_element();
    if [
        "drawing",
        "legacyDrawing",
        "picture",
        "oleObjects",
        "controls",
    ]
    .iter()
    .any(|name| child(root, name).is_some())
    {
        return Err(format!(
            "第二個檔案的「{}」有圖片、圖表或註解，接過去會遺失",
            sheet.name
        ));
    }
    let lost: Vec<_> = [
        ("conditionalFormatting", "條件式格式"),
        ("dataValidations", "資料驗證"),
        ("hyperlinks", "超連結"),
        ("tableParts", "表格樣式"),
        ("extLst", "擴充功能（如走勢圖）"),
    ]
    .iter()
    .filter(|(tag, _)| child(root, tag).is_some())
    .map(|(_, label)| *label)
    .collect();
    if !lost.is_empty() {
        notes.push(format!("「{}」的{}沒有帶過來", sheet.name, lost.join("、")));
    }
    Ok(())
}

/// 產生要插入的列，並回傳有幾個公式改成了計算結果。
fn copy_rows(
    package: &Package,
    source: &str,
    sheet: &Sheet,
    plan: &Plan,
    styles: &StyleMap,
) -> Result<(String, usize), String> {
    let rels = package.relationships(&package.main_part()?)?;
    let strings_xml = match rels.iter().find(|r| r.kind == "sharedStrings") {
        Some(rel) => package.text(&rel.target)?,
        None => "<sst/>",
    };
    let strings_doc = parse(strings_xml)?;
    let strings: Vec<Node> = strings_doc
        .root_element()
        .children()
        .filter(Node::is_element)
        .collect();

    let doc = parse(source)?;
    let mut shared = BTreeMap::new();
    let mut output = String::new();
    let mut frozen = 0;
    for (row, node) in numbered_rows(doc.root_element())? {
        let new_row = plan.new_row(row);
        if let Some(new_row) = new_row {
            output += &format!("<row xmlns=\"{MAIN}\" r=\"{new_row}\"");
            for name in ["ht", "customHeight", "hidden", "outlineLevel", "collapsed"] {
                if let Some(value) = node.attribute(name) {
                    output += &format!(" {name}=\"{}\"", escape(value));
                }
            }
            if node.attribute("s").is_some() {
                let style = styles.get(node.attribute("s"))?;
                output += &format!(" s=\"{style}\" customFormat=\"1\"");
            }
            output.push('>');
        }
        for (column, cell) in numbered_cells(node)? {
            // 共用公式的本體可能在被略過的列，所以每一格都要看過
            let formula = read_formula(cell, (column, row), &mut shared);
            let Some(new_row) = new_row else { continue };
            let mut kind = cell.attribute("t").unwrap_or("n");
            let mut content = String::new();
            if let Some(formula) = formula {
                let moved = formula.and_then(|(text, dx, dy)| {
                    formula::relocate(&text, dx, dy, |r, in_range| {
                        plan.referenced_row(r, in_range)
                    })
                });
                match moved {
                    Some(text) => content += &format!("<f>{}</f>", escape(&text)),
                    None if child(cell, "v").is_none() => {
                        return Err(format!(
                            "「{}」的公式還沒有計算結果，請先用 Excel 開啟並存檔",
                            sheet.name
                        ));
                    }
                    None => frozen += 1,
                }
            }
            let value = child(cell, "v").and_then(|n| n.text());
            match kind {
                "s" => {
                    kind = "inlineStr";
                    let text = *shared_string(value.unwrap_or_default(), &strings)?;
                    content += &format!("<is>{}</is>", copy_children(text));
                }
                "inlineStr" => {
                    let text = child(cell, "is").map(copy_children).unwrap_or_default();
                    content += &format!("<is>{text}</is>");
                }
                _ => {
                    if let Some(value) = value {
                        content += &format!("<v>{}</v>", escape(value));
                    }
                }
            }
            output += &format!(
                "<c r=\"{}{new_row}\" s=\"{}\" t=\"{kind}\">{content}</c>",
                column_name(column),
                styles.get(cell.attribute("s"))?,
            );
        }
        if new_row.is_some() {
            output += "</row>";
        }
    }
    Ok((output, frozen))
}

/// 公式本體，以及要平移的欄數、列數
type Formula = (String, i64, i64);

/// 沒有公式回傳 `None`；有公式但無法搬移（陣列公式等）回傳 `Some(None)`。
fn read_formula(
    cell: Node,
    (column, row): (u32, u32),
    shared: &mut BTreeMap<String, (String, u32, u32)>,
) -> Option<Option<Formula>> {
    let node = child(cell, "f")?;
    let text = node.text().unwrap_or_default().to_string();
    // 動態陣列的資訊放在另一個零件，搬不過來
    if cell.has_attribute("cm") {
        return Some(None);
    }
    Some(match node.attribute("t").unwrap_or("normal") {
        "normal" if !text.is_empty() => Some((text, 0, 0)),
        "shared" => {
            let id = node.attribute("si").unwrap_or_default().to_string();
            if !text.is_empty() {
                shared.insert(id.clone(), (text, column, row));
            }
            shared.get(&id).map(|(text, from_column, from_row)| {
                let dx = i64::from(column) - i64::from(*from_column);
                let dy = i64::from(row) - i64::from(*from_row);
                (text.clone(), dx, dy)
            })
        }
        _ => None,
    })
}

fn append_rows(
    package: &mut Package,
    target: &Sheet,
    rows: &str,
    merges: &[String],
) -> Result<(), String> {
    let text = package.text(&target.part)?;
    let doc = parse(text)?;
    let root = doc.root_element();
    let end = target.end();
    let data = child(root, "sheetData").ok_or("工作表沒有資料區")?;

    // 最後一列下面只剩格式的空白列，讓位給新的列
    let mut edits: Vec<_> = numbered_rows(root)?
        .into_iter()
        .filter(|(row, _)| *row > end)
        .map(|(_, node)| (node.range(), String::new()))
        .collect();
    edits.push(append_child(text, data, rows));
    if let Some(dimension) = child(root, "dimension") {
        edits.push((dimension.range(), String::new()));
    }

    match child(root, "mergeCells") {
        Some(node) => {
            let mut kept = String::new();
            for area in node.children().filter(Node::is_element) {
                let top = area.attribute("ref").and_then(parse_area).map(|a| a.1);
                if top.is_some_and(|top| top <= end) {
                    kept += &text[area.range()];
                }
            }
            let all = kept + &merges.concat();
            edits.push((node.range(), merge_cells(&all)));
        }
        None => {
            // 規格規定了元素的先後順序
            let before = [
                "sheetData",
                "sheetCalcPr",
                "sheetProtection",
                "protectedRanges",
                "scenarios",
                "autoFilter",
                "sortState",
                "dataConsolidate",
                "customSheetViews",
            ];
            let position = root
                .children()
                .filter(|n| before.contains(&n.tag_name().name()))
                .map(|n| n.range().end)
                .max()
                .unwrap_or(data.range().end);
            edits.push((position..position, merge_cells(&merges.concat())));
        }
    }
    let edited = splice(text, edits);
    parse(&edited)?;
    package.set(&target.part, edited);
    Ok(())
}

/// 空的 mergeCells 會讓 Excel 認為檔案損毀，所以沒有內容就不寫。
fn merge_cells(content: &str) -> String {
    if content.is_empty() {
        return String::new();
    }
    // 內容可能帶著第一份的命名空間前綴，所以不用預設命名空間以外的寫法
    format!("<mergeCells xmlns=\"{MAIN}\">{content}</mergeCells>")
}

fn add_sheet(
    package: &mut Package,
    sheet: &Sheet,
    source: &str,
    rows: &str,
    merges: &[String],
    styles: &StyleMap,
) -> Result<(), String> {
    let doc = parse(source)?;
    let mut columns = String::new();
    for column in child(doc.root_element(), "cols")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(Node::is_element)
    {
        columns += "<col";
        for attribute in column.attributes().filter(|a| a.namespace().is_none()) {
            let value = match attribute.name() {
                "style" => styles.get(Some(attribute.value()))?.to_string(),
                _ => escape(attribute.value()),
            };
            columns += &format!(" {}=\"{value}\"", attribute.name());
        }
        columns += "/>";
    }
    if !columns.is_empty() {
        columns = format!("<cols>{columns}</cols>");
    }
    let content = format!(
        "<worksheet xmlns=\"{MAIN}\">{columns}<sheetData>{rows}</sheetData>{}</worksheet>",
        merge_cells(&merges.concat())
    );
    parse(&content)?;

    let main = package.main_part()?;
    let name = package.free_name("xl/worksheets/eaten", "xml");
    let id = package.attach(&main, "worksheet", &name, WORKSHEET, content.into_bytes())?;
    let text = package.text(&main)?;
    let doc = parse(text)?;
    let list = child(doc.root_element(), "sheets").ok_or("找不到工作表")?;
    let number = list
        .children()
        .filter_map(|n| n.attribute("sheetId")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    let entry = format!(
        "<sheet xmlns=\"{MAIN}\" xmlns:r=\"{RELATIONSHIPS}\" name=\"{}\" sheetId=\"{number}\" r:id=\"{id}\"/>",
        escape(&sheet.name)
    );
    let edited = splice(text, vec![append_child(text, list, &entry)]);
    package.set(&main, edited);
    Ok(())
}

/// 第一份的公式可能涵蓋新接的列（例如整欄加總），開啟時要重算。
fn recalculate_on_open(package: &mut Package) -> Result<(), String> {
    let main = package.main_part()?;
    let text = package.text(&main)?;
    let doc = parse(text)?;
    let root = doc.root_element();
    let edit = if let Some(node) = child(root, "calcPr") {
        match node.attribute_node("fullCalcOnLoad") {
            Some(attribute) => (attribute.range_value(), "1".into()),
            None => {
                let end = node.range().start + text[node.range()].find("calcPr").unwrap_or(0) + 6;
                (end..end, " fullCalcOnLoad=\"1\"".into())
            }
        }
    } else {
        let before = [
            "sheets",
            "functionGroups",
            "externalReferences",
            "definedNames",
        ];
        let position = root
            .children()
            .filter(|n| before.contains(&n.tag_name().name()))
            .map(|n| n.range().end)
            .max()
            .ok_or("找不到工作表")?;
        (
            position..position,
            format!("<calcPr xmlns=\"{MAIN}\" fullCalcOnLoad=\"1\"/>"),
        )
    };
    let edited = splice(text, vec![edit]);
    parse(&edited)?;
    package.set(&main, edited);
    Ok(())
}

/// 複製節點本身，只保留標準元素。
pub fn copy_node(node: Node, changes: &[(&str, String)]) -> String {
    let name = node.tag_name().name();
    let mut output = format!("<{name}");
    for attribute in node.attributes() {
        let is_changed = changes.iter().any(|(n, _)| *n == attribute.name());
        let prefix = match attribute.namespace() {
            None => "",
            Some("http://www.w3.org/XML/1998/namespace") => "xml:",
            Some(_) => continue,
        };
        if !is_changed {
            output += &format!(
                " {prefix}{}=\"{}\"",
                attribute.name(),
                escape(attribute.value())
            );
        }
    }
    for (name, value) in changes {
        output += &format!(" {name}=\"{value}\"");
    }
    format!("{output}>{}</{name}>", copy_children(node))
}

fn copy_children(node: Node) -> String {
    let mut output = String::new();
    for n in node.children() {
        if n.is_text() {
            output += &escape(n.text().unwrap_or_default());
        } else if n.tag_name().namespace() == Some(MAIN) && n.tag_name().name() != "extLst" {
            output += &copy_node(n, &[]);
        }
    }
    output
}

fn parse_cell(reference: &str) -> Option<(u32, u32)> {
    let reference = reference.replace('$', "");
    let split = reference.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = reference.split_at(split);
    if !(1..=3).contains(&letters.len()) {
        return None;
    }
    let column = letters.bytes().try_fold(0, |n, b| {
        b.is_ascii_alphabetic()
            .then(|| n * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1)
    })?;
    Some((column, digits.parse().ok()?))
}

fn parse_area(reference: &str) -> Option<Area> {
    let (from, to) = reference.split_once(':').unwrap_or((reference, reference));
    let ((left, top), (right, bottom)) = (parse_cell(from)?, parse_cell(to)?);
    Some((left, top, right, bottom))
}

fn column_name(mut column: u32) -> String {
    let mut name = String::new();
    while column > 0 {
        column -= 1;
        name.insert(0, char::from(b'A' + (column % 26) as u8));
        column /= 26;
    }
    name
}

#[cfg(test)]
mod tests;
