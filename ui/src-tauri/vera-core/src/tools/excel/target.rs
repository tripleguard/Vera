use super::{json, xml, LazyLock, Regex, Value};

// A single explicit destination needs one scalar. Bind its coordinates in
// Rust and send the normal workbook transaction through the same validator.
pub(crate) struct CellTarget {
    address: String,
    sheet: String,
}

impl CellTarget {
    pub fn parse(text: &str) -> Option<Self> {
        static CELL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"(?i)\b(?:в\s+ячейку|(?:in|into|to)\s+cell)\s+([a-z]{1,3}[1-9]\d{0,6})\s+(?:(?:на\s+)?лист[ае]|(?:on\s+)?sheet)\s+([\w-]+)(?:[.!]?\s*$|[,;])").unwrap()
        });
        static ADDR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\b[a-z]{1,3}[1-9]\d{0,6}\b").unwrap());
        let caps = CELL.captures(text)?;
        if ADDR.find_iter(text).take(2).count() != 1 {
            return None;
        }
        Some(Self {
            address: caps[1].to_ascii_uppercase(),
            sheet: caps[2].to_owned(),
        })
    }

    pub fn constrain(&self, def: &mut Value) {
        let schema = &mut def["function"]["parameters"]["properties"]["changes"];
        schema["minItems"] = json!(1);
        schema["maxItems"] = json!(1);
        let item = &mut schema["items"]["properties"];
        item["sheet"]["enum"] = json!([self.sheet]);
        item["start"]["enum"] = json!([self.address]);
        item["values"] = json!({"type":"array","minItems":1,"maxItems":1,
            "description":"Exactly one row with one value: [[value]]. No headers or labels.",
            "items":{"type":"array","minItems":1,"maxItems":1}});
    }

    pub fn accepts(&self, args: &Value) -> bool {
        let Some([change]) = args["changes"].as_array().map(Vec::as_slice) else {
            return false;
        };
        let Some([row]) = change["values"].as_array().map(Vec::as_slice) else {
            return false;
        };
        let Some([cell]) = row.as_array().map(Vec::as_slice) else {
            return false;
        };
        change["start"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(&self.address))
            && change["sheet"] == self.sheet
            && !cell.is_null()
            && xml::cell_body(cell).is_ok()
    }
}

#[test]
fn reject_extra_headers_and_wrong_positions() {
    let target = CellTarget::parse("Запиши результат в ячейку C12 листа Лето.").unwrap();
    let mut args = json!({"changes":[{"start":"C12","sheet":"Лето","values":[["label",42]]}]});
    assert!(!target.accepts(&args));
    args["changes"][0]["values"] = json!([[42]]);
    assert!(target.accepts(&args));
    args["changes"][0]["start"] = json!("D12");
    assert!(!target.accepts(&args));
    assert!(CellTarget::parse("Put values in cell C3 on sheet Data, then in D3").is_none());
}
