use std::cell::Cell;
use std::path::PathBuf;
use tempfile::TempDir;

thread_local! {
    static ROOT: TempDir = tempfile::Builder::new().prefix("onlinerpg-test-").tempdir().expect("test directory");
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// Returns an unused file or directory path cleaned up when this thread exits.
pub fn unique_temp_dir(name: &str) -> PathBuf {
    assert!(!name.contains(['/', '\\']));
    let id = NEXT.get();
    NEXT.set(id + 1);
    ROOT.with(|root| root.path().join(format!("{id}-{name}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread};

    #[test]
    fn cleans_up_on_success_and_panic_without_touching_other_threads() {
        let keep = unique_temp_dir("bow_over_fence_1.5");
        fs::create_dir(&keep).unwrap();
        for fail in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            let worker = thread::spawn(move || {
                let path = unique_temp_dir("bow_over_fence_1.5");
                assert_ne!(path, unique_temp_dir("bow_over_fence_1.5"));
                fs::create_dir_all(path.join("capes")).unwrap();
                fs::write(path.join("capes/crest.png"), b"test").unwrap();
                tx.send(path).unwrap();
                assert!(!fail, "simulate a failing test");
            });
            assert_eq!(worker.join().is_err(), fail);
            let path = rx.recv().unwrap();
            assert!(!path.parent().unwrap().exists());
            assert!(keep.is_dir());
        }
    }
}
