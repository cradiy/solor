//! Native directory creation and lookup semantics.

use futures::executor::block_on;
use solor_io::{CreateOptions, DirectoryEntryKind, IoExecutor, LocationHandle};

#[test]
fn directory_creation_is_recursive_idempotent_and_preserves_conflicting_files() {
    block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("root");
        let root = LocationHandle::from_path(
            &path,
            IoExecutor::new(|work| {
                std::thread::spawn(work);
            }),
        );
        for invalid in [
            "",
            "/absolute",
            "../escape",
            "a//b",
            "a/./b",
            "a/../b",
            "a\\b",
        ] {
            assert!(root.create_dir(invalid).await.is_err());
            assert!(!path.exists());
        }
        root.create_dir("资料/empty").await.unwrap();
        assert!(root.read_dir("资料/empty").await.unwrap().is_empty());
        let file = root
            .create_file("资料/keep", CreateOptions::default())
            .await
            .unwrap();
        file.write(b"preserved".to_vec()).await.unwrap();
        root.create_dir("资料/empty").await.unwrap();
        root.create_dir("资料").await.unwrap();
        assert_eq!(root.read_dir("资料").await.unwrap().len(), 2);
        assert!(root.create_dir("资料/keep").await.is_err());
        assert!(root.create_dir("资料/keep/child").await.is_err());
        assert_eq!(file.read().await.unwrap(), b"preserved");
    });
}

#[test]
fn listings_and_lookup_preserve_names_and_reject_missing_or_wrong_kind() {
    block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = LocationHandle::from_path(
            temp.path(),
            IoExecutor::new(|work| {
                std::thread::spawn(work);
            }),
        );
        let file = root
            .create_file("资料/note.txt", CreateOptions::default())
            .await
            .unwrap();
        file.write(b"existing".to_vec()).await.unwrap();
        let entries = root.read_dir("").await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, DirectoryEntryKind::Directory);
        let entries = root.read_dir(&entries[0].name).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, DirectoryEntryKind::File);
        let reopened = root
            .open_file(std::path::Path::new("资料").join(&entries[0].name))
            .await
            .unwrap();
        assert_eq!(reopened.read().await.unwrap(), b"existing");
        for invalid in [
            "../escape",
            "/absolute",
            "资料//note.txt",
            "资料/./note.txt",
            "资料/../note.txt",
        ] {
            assert!(root.open_file(invalid).await.is_err());
            assert!(root.read_dir(invalid).await.is_err());
        }
        assert!(root.open_file("").await.is_err());
        assert!(root.open_file("资料").await.is_err());
        assert!(root.read_dir("资料/note.txt").await.is_err());
        assert!(root.open_file("missing").await.is_err());
        assert!(root.read_dir("missing").await.is_err());
        assert!(!temp.path().join("missing").exists());

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use std::os::unix::ffi::OsStringExt;
            let name = std::ffi::OsString::from_vec(b"raw-\xff".to_vec());
            std::fs::write(temp.path().join(&name), b"raw").unwrap();
            let entries = root.read_dir("").await.unwrap();
            let raw = entries.iter().find(|entry| entry.name == name).unwrap();
            assert_eq!(
                root.open_file(&raw.name)
                    .await
                    .unwrap()
                    .read()
                    .await
                    .unwrap(),
                b"raw"
            );
            let unusual = std::path::Path::new("docs: 2026").join("draft\\final. ");
            std::fs::create_dir(temp.path().join("docs: 2026")).unwrap();
            std::fs::write(temp.path().join(&unusual), b"literal name").unwrap();
            assert_eq!(root.read_dir("docs: 2026").await.unwrap().len(), 1);
            assert_eq!(
                root.open_file(unusual).await.unwrap().read().await.unwrap(),
                b"literal name"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("资料", temp.path().join("link")).unwrap();
            let entries = root.read_dir("").await.unwrap();
            assert_eq!(
                entries
                    .iter()
                    .find(|entry| entry.name == "link")
                    .unwrap()
                    .kind,
                DirectoryEntryKind::Symlink
            );
            assert_eq!(root.read_dir("link").await.unwrap().len(), 1);
        }
    });
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[test]
fn home_and_desktop_locations_match_convenience_helpers() {
    use solor_io::{FileSystem, SystemLocation, desktop_dir, home_dir};

    block_on(async {
        let fs = FileSystem::current("solor-io-test").unwrap();

        let expected_home = home_dir();
        assert_eq!(expected_home, std::env::home_dir());
        let resolved_home = fs.location(SystemLocation::Home).await;
        match expected_home {
            Some(path) => {
                assert!(path.is_absolute());
                assert_eq!(resolved_home.unwrap().path(), Some(path.as_path()));
            }
            None => assert!(resolved_home.is_err()),
        }

        let expected_desktop = desktop_dir();
        let resolved_desktop = fs.location(SystemLocation::Desktop).await;
        match expected_desktop {
            Some(path) => {
                assert!(path.is_absolute());
                assert_eq!(resolved_desktop.unwrap().path(), Some(path.as_path()));
            }
            None => assert!(resolved_desktop.is_err()),
        }
    });
}
