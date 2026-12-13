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

    let mut services = std::collections::BTreeSet::new();
    for line in text.lines() {
        services.insert(line.split(' ').next().unwrap());
    }
    for category in ["help", "parameters", "templates"] {
        println!("cargo:rerun-if-changed=data/{category}");
        let mut entries = String::from("&[");
        for service in &services {
            entries.push_str(&format!(r#"("{service}",include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"),"/data/{category}/{service}.zlib"))),"#));
        }
        entries.push(']');
        fs::write(dir.join(format!("{category}.rs")), entries).unwrap();
    }
}
