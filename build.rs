use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=data/commands.txt");
    let text = fs::read_to_string("data/commands.txt").unwrap();
    let mut commands = String::new();
    let mut offsets = vec![0u32];
    let mut previous = "";
    for path in text.lines() {
        assert!(previous < path, "duplicate or unordered command: {path}");
        commands.push_str(path);
        offsets.push(u32::try_from(commands.len()).unwrap());
        previous = path;
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dir.join("commands"), commands).unwrap();
    fs::write(dir.join("offsets.rs"), format!("&{offsets:?}")).unwrap();
}
