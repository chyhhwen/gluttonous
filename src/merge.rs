//! 第一個檔案吃掉第二個：內容接在後面，第二個移到資源回收筒。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use crate::{excel, pdf, text, word};

pub const EXTENSIONS: [&str; 6] = ["docx", "xlsx", "pdf", "txt", "csv", "md"];

/// 回傳要提醒使用者的事項。
pub fn eat(first: &Path, second: &Path) -> Result<Vec<String>, String> {
    // 換成實際路徑，捷徑（符號連結）才不會被一般檔案取代
    let [first, second] = [first, second].map(|p| {
        p.canonicalize()
            .map_err(|e| format!("找不到 {}：{e}", file_name(p)))
    });
    let (first, second) = (first?, second?);
    if first == second {
        return Err("兩個是同一個檔案".into());
    }
    let kind = extension(&first);
    if !EXTENSIONS.contains(&kind.as_str()) {
        return Err(format!(
            "不支援這種檔案，可以吃的有：{}",
            EXTENSIONS.join("、")
        ));
    }
    if kind != extension(&second) {
        return Err("兩個檔案的格式不同".into());
    }

    // 合併期間鎖住兩個檔案，別人改不了
    let (first_lock, first_data) = read_locked(&first)?;
    let (second_lock, second_data) = read_locked(&second)?;
    let (merged, mut notes) = match kind.as_str() {
        "docx" => word::merge(&first_data, &second_data),
        "xlsx" => excel::merge(&first_data, &second_data),
        "pdf" => pdf::merge(&first_data, &second_data),
        _ => text::merge(&first_data, &second_data, kind == "csv"),
    }?;

    // 先寫到旁邊的暫存檔再取代，中途失敗時原檔不變
    let temp = first.with_file_name(format!("~{}.eating", file_name(&first)));
    let replaced = write_checked(&temp, &merged).and_then(|()| {
        drop(first_lock);
        fs::rename(&temp, &first)
    });
    if let Err(e) = replaced {
        // 已存在的檔案不是這次寫的，不能刪
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(format!(
                "旁邊有上次中斷留下的 {}，請先刪除",
                file_name(&temp)
            ));
        }
        let _ = fs::remove_file(&temp);
        return Err(format!("無法寫入 {}：{e}", file_name(&first)));
    }

    drop(second_lock);
    if let Err(e) = trash::delete(&second) {
        notes.push(format!(
            "已合併，但第二個檔案移不到資源回收筒，還留在原處（{e}）"
        ));
    }
    Ok(notes)
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

/// 要求獨佔與寫入權限，檔案開著或唯讀時會失敗。
fn read_locked(path: &Path) -> Result<(File, Vec<u8>), String> {
    let mut data = Vec::new();
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(path)
        .and_then(|mut file| file.read_to_end(&mut data).map(|_| file))
        .map(|file| (file, data))
        .map_err(|e| {
            format!(
                "{} 打不開，請確認沒有被其他程式開著，也不是唯讀：{e}",
                file_name(path)
            )
        })
}

fn write_checked(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    if fs::read(path)? != data {
        return Err(std::io::Error::other("寫入的內容不正確"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_without_touching_files() {
        let folder = std::env::temp_dir().join(format!("gluttonous-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let [a, b, c] = ["a.txt", "b.txt", "c.csv"].map(|name| folder.join(name));
        for path in [&a, &b, &c] {
            fs::write(path, "x").unwrap();
        }

        assert!(eat(&a, &a).unwrap_err().contains("同一個"));
        assert!(eat(&a, &c).unwrap_err().contains("格式不同"));
        let open = File::open(&b).unwrap();
        assert!(eat(&a, &b).unwrap_err().contains("打不開"));
        drop(open);
        // 別的程式開著第一個檔案時也不能動到第二個
        let open = File::open(&a).unwrap();
        assert!(eat(&a, &b).is_err());
        drop(open);

        for path in [&a, &b, &c] {
            assert_eq!(fs::read(path).unwrap(), b"x");
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        fs::remove_dir_all(&folder).unwrap();
    }
}
