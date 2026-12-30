//! Word 與 Excel 共用：把檔案當成一包 XML 零件來讀寫，沒改到的零件原封不動。

use std::io::{Cursor, Read, Write};
use std::ops::Range;

use roxmltree::{Document, Node};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

pub const RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CONTENT_TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

pub struct Package {
    parts: Vec<(String, Vec<u8>)>,
}

pub struct Relationship {
    pub id: String,
    /// 類型網址的最後一段，例如 `worksheet`
    pub kind: String,
    /// 零件在壓縮檔裡的完整路徑
    pub target: String,
}

impl Package {
    pub fn open(data: &[u8]) -> Result<Self, String> {
        // 有密碼的 Office 檔不是 zip，而是 OLE 容器
        if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err("檔案有密碼保護，請先解除密碼".into());
        }
        let broken = |e: &dyn std::fmt::Display| format!("檔案已損壞或格式不符：{e}");
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|e| broken(&e))?;
        let mut parts = Vec::new();
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).map_err(|e| broken(&e))?;
            let name = file.name().map_err(|e| broken(&e))?.replace('\\', "/");
            let mut content = Vec::new();
            file.read_to_end(&mut content).map_err(|e| broken(&e))?;
            if !name.ends_with('/') {
                parts.push((name, content));
            }
        }
        Ok(Self { parts })
    }

    pub fn save(&self) -> Result<Vec<u8>, String> {
        let write = || -> zip::result::ZipResult<Vec<u8>> {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            for (name, content) in &self.parts {
                zip.start_file(name, SimpleFileOptions::default())?;
                zip.write_all(content)?;
            }
            Ok(zip.finish()?.into_inner())
        };
        write().map_err(|e| format!("無法產生檔案：{e}"))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.parts.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    }

    pub fn text(&self, name: &str) -> Result<&str, String> {
        let (_, content) = self
            .parts
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("檔案缺少 {name}"))?;
        let text = std::str::from_utf8(content).map_err(|_| format!("{name} 不是 UTF-8"))?;
        Ok(text.trim_start_matches('\u{feff}'))
    }

    /// 新增零件，已存在就取代。
    pub fn set(&mut self, name: &str, content: impl Into<Vec<u8>>) {
        let content = content.into();
        match self
            .parts
            .iter_mut()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
        {
            Some(part) => part.1 = content,
            None => self.parts.push((name.into(), content)),
        }
    }

    /// 主文件（document.xml 或 workbook.xml）的路徑。
    pub fn main_part(&self) -> Result<String, String> {
        self.relationships("")?
            .into_iter()
            .find(|r| r.kind == "officeDocument")
            .map(|r| r.target)
            .ok_or_else(|| "找不到主文件".into())
    }

    pub fn relationships(&self, part: &str) -> Result<Vec<Relationship>, String> {
        let rels = rels_path(part);
        if !self.contains(&rels) {
            return Ok(Vec::new());
        }
        let doc = parse(self.text(&rels)?)?;
        Ok(doc
            .root_element()
            .children()
            .filter(|n| n.is_element() && n.attribute("TargetMode") != Some("External"))
            .filter_map(|n| {
                Some(Relationship {
                    id: n.attribute("Id")?.into(),
                    kind: n.attribute("Type")?.rsplit('/').next()?.into(),
                    target: resolve(part, n.attribute("Target")?),
                })
            })
            .collect())
    }

    /// 加入新零件並從 `owner` 連過去，回傳關聯 id。
    pub fn attach(
        &mut self,
        owner: &str,
        kind: &str,
        name: &str,
        content_type: &str,
        content: Vec<u8>,
    ) -> Result<String, String> {
        let rels = rels_path(owner);
        if !self.contains(&rels) {
            self.set(&rels, format!("<Relationships xmlns=\"{PACKAGE_RELS}\"/>"));
        }
        let used = self.text(&rels)?;
        let id = (1..)
            .map(|n| format!("rIdEaten{n}"))
            .find(|id| !used.contains(&format!("\"{id}\"")))
            .expect("編號用不完");
        let link = format!(
            "<Relationship xmlns=\"{PACKAGE_RELS}\" Id=\"{id}\" Type=\"{RELATIONSHIPS}/{kind}\" Target=\"/{name}\"/>"
        );
        let linked = append_to_root(used, &link)?;
        let typed = append_to_root(
            self.text("[Content_Types].xml")?,
            &format!(
                "<Override xmlns=\"{CONTENT_TYPES}\" PartName=\"/{name}\" ContentType=\"{content_type}\"/>"
            ),
        )?;
        self.set(&rels, linked);
        self.set("[Content_Types].xml", typed);
        self.set(name, content);
        Ok(id)
    }

    /// 還沒被用掉的零件名稱。
    pub fn free_name(&self, prefix: &str, extension: &str) -> String {
        (1..)
            .map(|n| format!("{prefix}{n}.{extension}"))
            .find(|name| !self.contains(name))
            .expect("編號用不完")
    }
}

pub fn parse(text: &str) -> Result<Document<'_>, String> {
    Document::parse(text).map_err(|e| format!("檔案內容無法解析：{e}"))
}

pub fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.tag_name().name() == name)
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        // 直接寫換行會被 XML 解析器改掉
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

/// 一次套用多處修改；範圍以原文的位置計算，彼此不重疊。
pub fn splice(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    let mut output = String::with_capacity(text.len());
    let mut position = 0;
    for (range, new) in edits {
        output += &text[position..range.start];
        output += &new;
        position = range.end;
    }
    output + &text[position..]
}

/// 在節點的最後面加入內容；節點可能是 `<a/>` 這種寫法。
pub fn append_child(text: &str, node: Node, new: &str) -> (Range<usize>, String) {
    let range = node.range();
    let raw = &text[range.clone()];
    if let Some(open) = raw.strip_suffix("/>") {
        let name = open[1..]
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or_default();
        (range.end - 2..range.end, format!(">{new}</{name}>"))
    } else {
        let end = range.start + raw.rfind("</").unwrap_or(raw.len());
        (end..end, new.into())
    }
}

fn append_to_root(text: &str, new: &str) -> Result<String, String> {
    let doc = parse(text)?;
    Ok(splice(
        text,
        vec![append_child(text, doc.root_element(), new)],
    ))
}

fn rels_path(part: &str) -> String {
    let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
    let slash = if folder.is_empty() { "" } else { "/" };
    format!("{folder}{slash}_rels/{file}.rels")
}

/// 關聯裡的路徑是相對於 `part` 所在的資料夾。
fn resolve(part: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.into();
    }
    let mut path: Vec<&str> = part.split('/').collect();
    path.pop();
    for piece in target.split('/') {
        match piece {
            ".." => drop(path.pop()),
            "." => {}
            _ => path.push(piece),
        }
    }
    path.join("/")
}

/// 節點的 `r:id` 指到哪個零件。
pub fn resolve_id<'r>(rels: &'r [Relationship], node: Node) -> Option<&'r Relationship> {
    let id = node.attribute((RELATIONSHIPS, "id"))?;
    rels.iter().find(|r| r.id == id)
}
