use serde_json::Value;
use unicode_width::UnicodeWidthStr;

fn cell(value: &Value, nested: bool) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) if nested => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|v| cell(v, true))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("'{k}': {}", cell(v, true)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn render(data: &Value) -> String {
    if data.as_array().is_some_and(Vec::is_empty) {
        return String::new();
    }
    let records = data
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(data));
    let mut names = std::collections::BTreeSet::new();
    for record in records {
        if let Some(row) = record.as_object() {
            names.extend(row.keys().cloned());
        }
    }
    let mut header: Vec<_> = names.into_iter().collect();
    let mut rows = vec![];
    if header.is_empty() {
        header.push("Column1".into());
        for record in records {
            rows.push(vec![cell(record, false)]);
        }
    } else {
        for record in records {
            rows.push(header.iter().map(|key| cell(&record[key], false)).collect());
        }
    }
    rows.insert(0, header);
    let mut widths = vec![0; rows[0].len()];
    for row in &rows {
        for (value, width) in row.iter().zip(&mut widths) {
            for line in value.split('\n') {
                *width = (*width).max(line.width());
            }
        }
    }
    let mut border = String::from("+");
    for width in &widths {
        border.push_str(&"-".repeat(width + 2));
        border.push('+');
    }
    border.push('\n');
    let mut text = border.clone();
    for (i, row) in rows.iter().enumerate() {
        let mut lines: Vec<_> = row.iter().map(|s| s.split('\n')).collect();
        let height = row.iter().map(|s| s.split('\n').count()).max().unwrap();
        for _ in 0..height {
            text.push('|');
            for (column, width) in lines.iter_mut().zip(&widths) {
                let value = column.next().unwrap_or_default();
                text.push(' ');
                text.push_str(value);
                text.push_str(&" ".repeat(width - value.width() + 1));
                text.push('|');
            }
            text.push('\n');
        }
        if i == 0 {
            text.push_str(&border);
        }
    }
    text.push_str(&border);
    text
}
