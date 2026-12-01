use super::static_path;
use std::path::PathBuf;

#[test]
fn request_paths_resolve_public_files_without_leaving_the_site() {
    assert_eq!(static_path("/?v=1"), Some(PathBuf::from("index.html")));
    assert_eq!(
        static_path("/images/a%20b.svg"),
        Some(PathBuf::from("images").join("a b.svg"))
    );
    for path in [
        "/../file",
        "/%2e%2e/file",
        "/sub%2f../file",
        "/sub%5c..",
        "/C%3a/file",
        "/%00",
        "//host/file",
    ] {
        assert_eq!(static_path(path), None, "{path}");
    }
    if cfg!(windows) {
        assert_eq!(static_path("/..%20/file"), None);
    }
}
