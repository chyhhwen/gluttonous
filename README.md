# gluttonous

文件把文件給吃了：把第二個檔案的內容接到第一個檔案後面的 Windows 小工具。

## 使用

1. 開啟 `gluttonous.exe`
2. 把檔案拖進視窗：先放第一個，再放第二個；放反了按「對調」
3. 按「合併」

第一個檔案會直接被改寫，第二個檔案移到資源回收筒。失敗時兩個檔案都不變。

## 支援格式

兩個檔案的格式要相同。

| 格式 | 接法 |
|---|---|
| docx | 內文接在最後，由 Word 開啟時展開 |
| xlsx | 接在同名工作表的最後一列下面；兩份都只有一張工作表時不看名稱，沒有同名的就新增 |
| pdf | 頁面接在最後一頁後面 |
| txt、csv、md | 文字接在最後，編碼跟著第一份 |

xlsx、csv 的標題列完全相同時只留第一份的；標題列裡有數字或公式時會保留。

## 限制

- docx 合併後要用 Word 開啟並存檔一次，其他軟體才保證看得到第二份的內容
- xlsx 第二份有圖片、圖表或註解時不合併；條件式格式、資料驗證、超連結不會帶過來
- xlsx 第二份的公式引用其他工作表、名稱或整欄時，改成計算結果
- pdf 第二份的書籤不會帶過來，表單欄位不能再填寫
- 不支援有密碼的檔案、有簽章的 PDF，以及 doc、xls 舊格式

## 建置

需要 Rust：

```
cargo test
cargo build --release
```

產出在 `target/release/gluttonous.exe`。推到 GitHub 的 `main` 後也會自動建置，
在 Actions 的 `gluttonous-windows-x64` 下載。

## 上架 Microsoft Store

見 [msix/README.md](msix/README.md)。
