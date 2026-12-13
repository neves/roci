#[test]
fn every_command_has_an_auditable_source() {
    let paths = include_str!("../data/commands.txt").lines();
    let inventory = include_str!("../data/inventory.tsv").lines().skip(1);
    assert_eq!(inventory.clone().count(), paths.clone().count());
    for (line, path) in inventory.zip(paths) {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 9);
        assert_eq!(fields[0], path);
        assert!(matches!(fields[1], "generated" | "custom"));
        assert!(!fields[2].is_empty());
        if fields[8] == "direct" {
            assert!(fields[3..8].iter().all(|v| !v.is_empty()), "{line}");
        } else {
            assert!(!fields[8].is_empty());
        }
    }
}
