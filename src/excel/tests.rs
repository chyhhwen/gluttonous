use super::*;

/// 最小的活頁簿；每張工作表是（名稱, sheetData 與之後的 XML）。
fn workbook(sheets: &[(&str, &str)]) -> Vec<u8> {
    let mut package = Package::open(
        &zip::ZipWriter::new(std::io::Cursor::new(Vec::new()))
            .finish()
            .unwrap()
            .into_inner(),
    )
    .unwrap();
    package.set(
        "[Content_Types].xml",
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
    );
    package.set(
        "xl/workbook.xml",
        format!("<workbook xmlns=\"{MAIN}\"><sheets/></workbook>"),
    );
    package
        .attach(
            "",
            "officeDocument",
            "xl/workbook.xml",
            "x",
            format!("<workbook xmlns=\"{MAIN}\"><sheets/></workbook>").into_bytes(),
        )
        .unwrap();
    let styles = format!(
        "<styleSheet xmlns=\"{MAIN}\"><numFmts count=\"1\"><numFmt numFmtId=\"164\" formatCode=\"0.0\"/></numFmts>\
         <fonts count=\"1\"><font/></fonts><fills count=\"1\"><fill/></fills><borders count=\"1\"><border/></borders>\
         <cellXfs count=\"2\"><xf numFmtId=\"0\"/><xf numFmtId=\"164\"/></cellXfs></styleSheet>"
    );
    package
        .attach(
            "xl/workbook.xml",
            "styles",
            "xl/styles.xml",
            "x",
            styles.into_bytes(),
        )
        .unwrap();
    for (i, (name, content)) in sheets.iter().enumerate() {
        let part = format!("xl/worksheets/sheet{i}.xml");
        let xml = format!("<worksheet xmlns=\"{MAIN}\">{content}</worksheet>");
        let id = package
            .attach("xl/workbook.xml", "worksheet", &part, "x", xml.into_bytes())
            .unwrap();
        let text = package.text("xl/workbook.xml").unwrap();
        let entry = format!(
            "<sheet xmlns:r=\"{RELATIONSHIPS}\" name=\"{name}\" sheetId=\"{}\" r:id=\"{id}\"/></sheets>",
            i + 1
        );
        let text = text
            .replace("<sheets/>", "<sheets></sheets>")
            .replace("</sheets>", &entry);
        package.set("xl/workbook.xml", text);
    }
    package.save().unwrap()
}

fn text(reference: &str, value: &str) -> String {
    format!("<c r=\"{reference}\" t=\"inlineStr\"><is><t>{value}</t></is></c>")
}

fn table(rows: &str) -> String {
    format!(
        "<sheetData><row r=\"1\">{}{}</row>{rows}</sheetData>",
        text("A1", "品名"),
        text("B1", "數量")
    )
}

fn sheet_xml(data: &[u8], index: usize) -> String {
    let package = Package::open(data).unwrap();
    let part = &read_sheets(&package).unwrap()[index].part;
    package.text(part).unwrap().into()
}

#[test]
fn appends_below_last_content_without_repeating_header() {
    // 第 3 列只有格式，要讓位；合併儲存格與公式跟著往下移
    let first = table(
        "<row r=\"2\"><c r=\"B2\"><v>1</v></c></row><row r=\"3\"><c r=\"B3\" s=\"1\"/></row>",
    );
    let second = table(
        "<row r=\"2\"><c r=\"B2\" s=\"1\"><f>SUM(A2:A3)</f><v>2</v></c></row>\
         <row r=\"3\"><c r=\"A3\"><f>B1</f><v>0</v></c></row>",
    ) + "<mergeCells count=\"1\"><mergeCell ref=\"C2:C3\"/></mergeCells>";
    let (output, notes) =
        merge(&workbook(&[("甲", &first)]), &workbook(&[("乙", &second)])).unwrap();
    let xml = sheet_xml(&output, 0);
    assert!(
        xml.contains("<c r=\"B3\" s=\"3\" t=\"n\"><f>SUM(A3:A4)</f><v>2</v></c>"),
        "{xml}"
    );
    assert!(xml.contains("<f>B1</f>"), "{xml}");
    assert!(xml.contains("ref=\"C3:C4\""), "{xml}");
    assert_eq!(xml.matches("品名").count(), 1);
    assert_eq!(xml.matches("r=\"3\"").count(), 1);
    assert_eq!(notes.len(), 1);
}

#[test]
fn numeric_first_row_is_data() {
    let sheet = "<sheetData><row><c><v>1</v></c></row><row><c><v>2</v></c></row></sheetData>";
    let book = workbook(&[("甲", sheet)]);
    let (output, _) = merge(&book, &book).unwrap();
    let sheets = read_sheets(&Package::open(&output).unwrap()).unwrap();
    assert_eq!(
        sheets[0].rows.keys().copied().collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
}

#[test]
fn unmatched_sheet_is_added_and_foreign_formula_becomes_value() {
    let data = table("<row r=\"2\"><c r=\"B2\"><f>丙!A1</f><v>7</v></c></row>");
    let first = workbook(&[("甲", &data), ("乙", &data)]);
    let second = workbook(&[("甲", &data), ("丙", &data)]);
    let (output, _) = merge(&first, &second).unwrap();
    let sheets = read_sheets(&Package::open(&output).unwrap()).unwrap();
    let names: Vec<_> = sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["甲", "乙", "丙"]);
    assert!(sheet_xml(&output, 2).contains("<c r=\"B2\" s=\"2\" t=\"n\"><v>7</v></c>"));
}

#[test]
fn refuses_to_lose_content() {
    let plain = workbook(&[("甲", &table(""))]);
    let drawing = workbook(&[("甲", &(table("") + "<drawing/>"))]);
    assert!(merge(&plain, &drawing).is_err());
    // 沒有計算結果又搬不了的公式
    let formula = table("<row r=\"2\"><c r=\"A2\"><f>SUM(A:A)</f></c></row>");
    assert!(merge(&plain, &workbook(&[("甲", &formula)])).is_err());
}
