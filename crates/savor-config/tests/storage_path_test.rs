#![allow(clippy::unwrap_used)]

use savor_config::StorageConfig;
use std::path::PathBuf;

#[test]
fn sqlite_paths_resolve_home_without_touching_disk() {
    let home_key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = PathBuf::from(std::env::var_os(home_key).unwrap());
    for (url, expected) in [
        ("sqlite://~/savor/db.sqlite", home.join("savor/db.sqlite")),
        ("sqlite://~", home),
        (
            "sqlite://~someone/db.sqlite",
            PathBuf::from("~someone/db.sqlite"),
        ),
        (
            "sqlite://relative/db.sqlite",
            PathBuf::from("relative/db.sqlite"),
        ),
        ("sqlite::memory:", PathBuf::from(":memory:")),
    ] {
        assert_eq!(
            StorageConfig { url: url.into() }.sqlite_path().unwrap(),
            expected
        );
    }
}
