//! 把第二份的格式加到第一份的樣式表後面，並記住編號怎麼對應。

use std::collections::BTreeMap;

use roxmltree::Node;

use super::{MAIN, copy_node};
use crate::ooxml::{Package, append_child, child, escape, parse, splice};

/// 第二份的格式編號加上 `offset` 就是新的編號。
pub struct StyleMap {
    offset: usize,
    count: usize,
}

impl StyleMap {
    /// 沒寫編號代表預設格式 0。
    pub fn get(&self, style: Option<&str>) -> Result<usize, String> {
        style
            .unwrap_or("0")
            .parse::<usize>()
            .ok()
            .filter(|index| *index < self.count)
            .map(|index| index + self.offset)
            .ok_or_else(|| "儲存格的格式編號不正確".into())
    }
}

pub fn merge(package: &mut Package, eaten: &Package) -> Result<StyleMap, String> {
    let part = find(package)?;
    let text = package.text(&part)?;
    let doc = parse(text)?;
    let root = doc.root_element();
    let eaten_doc = parse(eaten.text(&find(eaten)?)?)?;
    let eaten_root = eaten_doc.root_element();
    let mut edits = Vec::new();

    // 自訂數字格式用自己的編號，重新分配
    let own_formats = items(root, "numFmts");
    let mut next = own_formats
        .iter()
        .filter_map(|n| n.attribute("numFmtId")?.parse::<u32>().ok())
        .fold(163, u32::max);
    let mut format_ids = BTreeMap::new();
    let mut formats = String::new();
    let eaten_formats = items(eaten_root, "numFmts");
    for node in &eaten_formats {
        next += 1;
        let code = node.attribute("formatCode").unwrap_or("General");
        format_ids.insert(node.attribute("numFmtId").unwrap_or_default(), next);
        formats += &format!(
            "<numFmt xmlns=\"{MAIN}\" numFmtId=\"{next}\" formatCode=\"{}\"/>",
            escape(code)
        );
    }
    if !formats.is_empty() {
        match child(root, "numFmts") {
            Some(node) => {
                edits.push(append_child(text, node, &formats));
                edits.extend(count_edit(node, own_formats.len() + eaten_formats.len()));
            }
            None => {
                let first = root.first_element_child().ok_or("樣式表是空的")?;
                let start = first.range().start;
                edits.push((
                    start..start,
                    format!("<numFmts xmlns=\"{MAIN}\">{formats}</numFmts>"),
                ));
            }
        }
    }

    let mut append = |section: &str, copy: &dyn Fn(Node) -> String| {
        let list = child(root, section).ok_or("第一個檔案的樣式表不完整")?;
        let (own, added) = (items(root, section).len(), items(eaten_root, section));
        // 前綴不一定相同，所以每個元素都自己宣告命名空間
        let content: String = added
            .iter()
            .map(|n| copy(*n).replacen('>', &format!(" xmlns=\"{MAIN}\">"), 1))
            .collect();
        edits.push(append_child(text, list, &content));
        edits.extend(count_edit(list, own + added.len()));
        Ok::<_, String>((own, added.len()))
    };
    let (fonts, _) = append("fonts", &|n| copy_node(n, &[]))?;
    let (fills, _) = append("fills", &|n| copy_node(n, &[]))?;
    let (borders, _) = append("borders", &|n| copy_node(n, &[]))?;
    let (offset, count) = append("cellXfs", &|n| {
        let moved = |name: &str, by: usize| {
            let old: usize = n.attribute(name).and_then(|v| v.parse().ok()).unwrap_or(0);
            (old + by).to_string()
        };
        let format = n.attribute("numFmtId").unwrap_or("0");
        let format = format_ids
            .get(format)
            .map_or_else(|| format.to_string(), u32::to_string);
        copy_node(
            n,
            &[
                ("numFmtId", format),
                ("fontId", moved("fontId", fonts)),
                ("fillId", moved("fillId", fills)),
                ("borderId", moved("borderId", borders)),
                ("xfId", "0".into()),
            ],
        )
    })?;

    let edited = splice(text, edits);
    parse(&edited)?;
    package.set(&part, edited);
    Ok(StyleMap { offset, count })
}

fn find(package: &Package) -> Result<String, String> {
    package
        .relationships(&package.main_part()?)?
        .into_iter()
        .find(|r| r.kind == "styles")
        .map(|r| r.target)
        .ok_or_else(|| "檔案沒有樣式表，請先用 Excel 開啟並存檔".into())
}

fn items<'a, 'i>(root: Node<'a, 'i>, section: &str) -> Vec<Node<'a, 'i>> {
    child(root, section)
        .into_iter()
        .flat_map(|n| n.children())
        .filter(Node::is_element)
        .collect()
}

fn count_edit(node: Node, count: usize) -> Option<(std::ops::Range<usize>, String)> {
    let attribute = node.attribute_node("count")?;
    Some((attribute.range_value(), count.to_string()))
}
