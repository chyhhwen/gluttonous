//! Word：把第二份整份嵌在第一份的最後面（altChunk），由 Word 開啟時展開。
//! 樣式、編號、圖片的衝突都交給 Word 處理。

use crate::ooxml::{Package, RELATIONSHIPS, append_child, child, parse, splice};

const MAIN: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const DOCX: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

pub fn merge(first: &[u8], second: &[u8]) -> Result<(Vec<u8>, Vec<String>), String> {
    // 先確認第二份是完整的 Word 檔
    let eaten = Package::open(second)?;
    check_body(&eaten)?;

    let mut package = Package::open(first)?;
    check_body(&package)?;
    let main = package.main_part()?;
    let name = package.free_name("word/eaten", "docx");
    let id = package.attach(&main, "aFChunk", &name, DOCX, second.to_vec())?;

    let text = package.text(&main)?;
    let doc = parse(text)?;
    let body = child(doc.root_element(), "body").ok_or("找不到內文")?;
    let chunk = format!("<altChunk xmlns=\"{MAIN}\" xmlns:r=\"{RELATIONSHIPS}\" r:id=\"{id}\"/>");
    // 內文最後的版面設定必須留在最後
    let edit = match body.last_element_child() {
        Some(last) if last.tag_name().name() == "sectPr" => {
            (last.range().start..last.range().start, chunk)
        }
        _ => append_child(text, body, &chunk),
    };
    let edited = splice(text, vec![edit]);
    parse(&edited)?;
    package.set(&main, edited);
    Ok((package.save()?, Vec::new()))
}

fn check_body(package: &Package) -> Result<(), String> {
    let main = package.main_part()?;
    let doc = parse(package.text(&main)?)?;
    let root = doc.root_element();
    if root.tag_name().namespace() != Some(MAIN) || child(root, "body").is_none() {
        return Err("不是一般的 Word 文件，請用 Word 另存成 .docx 再試".into());
    }
    Ok(())
}
