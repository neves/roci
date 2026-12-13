use std::{
    io::{self, Read},
    path::Path,
};
use tempfile::NamedTempFile;

pub fn save(reader: &mut dyn Read, destination: &Path, expected: Option<u64>) -> io::Result<()> {
    let dir = destination.parent().unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(dir)?;
    let received = io::copy(reader, &mut temp)?;
    if expected.is_some_and(|size| size != received) {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "incomplete download",
        ));
    }
    temp.persist(destination).map(|_| ()).map_err(|e| e.error)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Interrupted;
    impl Read for Interrupted {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("connection reset"))
        }
    }
    #[test]
    fn incomplete_transfers_leave_the_original_file_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("object");
        std::fs::write(&path, b"original").unwrap();
        assert!(save(&mut Interrupted, &path, None).is_err());
        assert!(save(&mut &b"part"[..], &path, Some(100)).is_err());
        assert!(save(&mut &b"data"[..], &dir.path().join("missing/file"), None).is_err());
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(save(&mut &b"data"[..], &folder, None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        save(&mut &b"new"[..], &path, Some(3)).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"new");
    }
}
