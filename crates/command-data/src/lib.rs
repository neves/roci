// Build the generated tables once per release profile and reuse them across CLI edits.
pub static COMMAND_PATHS: &str = include_str!(concat!(env!("OUT_DIR"), "/commands"));
pub static COMMAND_OFFSETS: &[u32] = include!(concat!(env!("OUT_DIR"), "/offsets.rs"));
pub static GENERATED_DATA: &str = include_str!(concat!(env!("OUT_DIR"), "/generated"));
pub static GENERATED_RANGES: &[[u32; 3]] =
    include!(concat!(env!("OUT_DIR"), "/generated-ranges.rs"));
pub static HELP: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/help.rs"));
pub static PARAMETERS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/parameters.rs"));
pub static TEMPLATES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/templates.rs"));
