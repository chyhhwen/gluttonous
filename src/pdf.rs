//! PDF：把第二份的頁面接在第一份最後一頁後面。

use lopdf::{Document, Object, ObjectId, dictionary};

pub fn merge(first: &[u8], second: &[u8]) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut document = open(first)?;
    let mut eaten = open(second)?;
    if is_signed(&document) {
        return Err("第一個檔案有數位簽章，合併會讓簽章失效".into());
    }
    let pages = document.get_pages().len() + eaten.get_pages().len();
    let catalog = eaten.catalog().map_err(broken)?;
    let mut notes = Vec::new();
    if catalog.has(b"Outlines") {
        notes.push("第二份的書籤沒有帶過來".into());
    }
    if catalog.has(b"AcroForm") {
        notes.push("第二份的表單欄位不能再填寫".into());
    }

    // 編號錯開，兩份的物件才不會互相覆蓋
    eaten.renumber_objects_with(document.max_id.max(eaten.max_id) + 1);
    let roots = [page_root(&document)?, page_root(&eaten)?];
    document.max_id = eaten.max_id;
    document.objects.append(&mut eaten.objects);
    if eaten.version > document.version {
        document.version = eaten.version;
    }

    // 兩棵頁面樹掛在同一個新的根下面，各自繼承的紙張大小與字型不受影響
    let root = document.add_object(dictionary! {
        "Type" => "Pages",
        "Count" => pages as i64,
        "Kids" => roots.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(),
    });
    for id in roots {
        document
            .get_dictionary_mut(id)
            .map_err(broken)?
            .set("Parent", root);
    }
    document.catalog_mut().map_err(broken)?.set("Pages", root);

    let mut output = Vec::new();
    document
        .save_to(&mut output)
        .map_err(|e| format!("無法產生 PDF：{e}"))?;
    if open(&output)?.get_pages().len() != pages {
        return Err("合併後的頁數不對，已放棄".into());
    }
    Ok((output, notes))
}

fn broken(e: lopdf::Error) -> String {
    format!("PDF 內容無法解析：{e}")
}

fn open(data: &[u8]) -> Result<Document, String> {
    let document = Document::load_mem(data).map_err(broken)?;
    if document.is_encrypted() || document.was_encrypted() {
        return Err("PDF 有密碼保護，請先解除密碼".into());
    }
    if document.get_pages().is_empty() {
        return Err("PDF 裡沒有頁面".into());
    }
    Ok(document)
}

fn page_root(document: &Document) -> Result<ObjectId, String> {
    document
        .catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(broken)
}

fn is_signed(document: &Document) -> bool {
    document
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .any(|d| d.has(b"ByteRange") && d.has(b"Contents"))
}
