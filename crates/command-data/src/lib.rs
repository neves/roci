use std::sync::OnceLock;

// Build the generated tables once per release profile and reuse them across CLI edits.
pub static COMMAND_PATHS: &str = include_str!(concat!(env!("OUT_DIR"), "/commands"));
pub static COMMAND_OFFSETS: &[u32] = include!(concat!(env!("OUT_DIR"), "/offsets.rs"));
pub static GENERATED_PATHS: &str = include_str!(concat!(env!("OUT_DIR"), "/generated-paths"));
static GENERATED_DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/generated"));
pub static GENERATED_RANGES: &[[u32; 4]] =
    include!(concat!(env!("OUT_DIR"), "/generated-ranges.rs"));
pub static HELP: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/help.rs"));
pub static PARAMETERS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/parameters.rs"));
pub static TEMPLATES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/templates.rs"));

pub fn generated_record(index: usize) -> &'static str {
    // The caller deserializes borrowed strings, so keep each requested
    // record available for the lifetime of the process.
    static RECORDS: [OnceLock<String>; GENERATED_RANGES.len()] =
        [const { OnceLock::new() }; GENERATED_RANGES.len()];
    RECORDS[index].get_or_init(|| {
        let [_, _, start, end] = GENERATED_RANGES[index];
        let decoded = lz4_flex::block::decompress_size_prepended(
            &GENERATED_DATA[start as usize..end as usize],
        )
        .expect("compressed generated operation");
        String::from_utf8(decoded).expect("generated operation UTF-8")
    })
}
