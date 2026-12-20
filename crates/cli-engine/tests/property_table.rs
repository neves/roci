mod support;

use proptest::prelude::*;
use roci_cli_engine::table::render;
use serde_json::json;

fn cell() -> impl Strategy<Value = String> {
    let glyph = prop::sample::select(vec!["x", "e\u{301}", "海", "🚀", "\n"]);
    prop::collection::vec(glyph, 0..10).prop_map(|s| s.concat())
}

// Independent display widths for the restricted alphabet, including headers
// and the None marker emitted for a missing field.
fn columns(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            '\u{301}' => 0,
            '海' | '🚀' => 2,
            _ => 1,
        })
        .sum()
}

#[test]
fn unicode_rows_keep_their_content_and_display_columns() {
    let rows = prop::collection::vec((cell(), prop::option::of(cell())), 0..8);
    support::runner("table", 108)
        .run(&rows, |rows| {
            // Anchor both headers even when all generated rows are sparse.
            let mut input = vec![json!({"b":"", "a":"海"})];
            let mut expected = vec![("a", "b"), ("海", "")];
            for (a, b) in &rows {
                input.push(match b {
                    Some(value) => json!({"b":value,"a":a}),
                    None => json!({"a":a}),
                });
                expected.push((a.as_str(), b.as_deref().unwrap_or("None")));
            }

            let output = render(&json!(input));
            let mut lines = output.lines();
            let border = lines.next().unwrap();
            let widths: Vec<_> = border.trim_matches('+').split('+').map(str::len).collect();
            prop_assert_eq!(widths.len(), 2);
            prop_assert!(border.chars().all(|c| matches!(c, '+' | '-')));
            let mut widest = [0, 0];
            for (index, (left, right)) in expected.into_iter().enumerate() {
                let mut a = left.split('\n');
                let mut b = right.split('\n');
                loop {
                    let pair = (a.next(), b.next());
                    if pair == (None, None) {
                        break;
                    }
                    let line = lines.next().unwrap();
                    let cells: Vec<_> = line.split('|').collect();
                    prop_assert_eq!(cells.len(), 4);
                    prop_assert!(cells[0].is_empty() && cells[3].is_empty());
                    for (i, content) in [pair.0.unwrap_or_default(), pair.1.unwrap_or_default()]
                        .into_iter()
                        .enumerate()
                    {
                        let padded = cells[i + 1];
                        prop_assert_eq!(columns(padded), widths[i]);
                        prop_assert_eq!(padded.trim_matches(' '), content);
                        prop_assert!(padded.starts_with(' ') && padded.ends_with(' '));
                        widest[i] = widest[i].max(columns(content));
                    }
                }
                if index == 0 {
                    prop_assert_eq!(lines.next(), Some(border));
                }
            }
            prop_assert_eq!(widths, widest.map(|w| w + 2));
            prop_assert_eq!(lines.next(), Some(border));
            prop_assert_eq!(lines.next(), None);
            Ok(())
        })
        .unwrap();
}

#[test]
fn recorded_empty_and_multiline_tables() {
    // iam-region-list-outputs3 and os-ns-get-tables2.
    assert_eq!(render(&json!([])), "");
    assert_eq!(
        render(&json!("long\nvalue")),
        "+---------+\n| Column1 |\n+---------+\n| long    |\n| value   |\n+---------+\n"
    );
}
