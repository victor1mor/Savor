#![allow(clippy::unwrap_used)]
use savor_domain::{
    formats::MediaFormat,
    media::{MediaKind, Protocol},
    urls::MediaUrl,
};
use serde_json::Value;
use std::process::{Command, Output};
use tempfile::TempDir;

fn cli(temp: &TempDir, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_savor-cli"));
    cmd.current_dir(temp.path())
        .args(args)
        .env("SAVOR_STORAGE_URL", "sqlite://check.db")
        .env("SAVOR_DOWNLOAD_RETRIES", "0")
        .env_remove("SAVOR_NETWORK_COOKIES_FILE")
        .env_remove("SAVOR_COOKIES_FILE");
    let out = cmd.output().unwrap();
    for bytes in [&out.stdout, &out.stderr] {
        let text = String::from_utf8_lossy(bytes);
        assert!(
            !text.contains("bilivideo.com")
                && !text.contains("akamaized.net")
                && !text.contains("do-not-retain")
        );
    }
    out
}

#[test]
fn bilibili_cli_registry_and_errors() {
    let temp = tempfile::tempdir().unwrap();
    let r = cli(&temp, &["extractor", "show", "bilibili"]);
    assert!(r.status.success());
    let desc: Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(desc["state"], "stable");
    assert!(desc["canary_url"].is_string());
    assert!(!savor_domain::redaction::redact_url(
        "https://space.bilibili.com/123/lists/456?type=season"
    )
    .contains("123"));
    for url in [
        "https://www.bilibili.com/video/av1?p=0",
        "https://www.bilibili.com/foo.m3u8",
        "https://live.bilibili.com/foo.mp4",
        "https://edge.bilivideo.com/test.m4s?x=do-not-retain",
    ] {
        assert_eq!(cli(&temp, &["inspect", url]).status.code(), Some(2));
    }
    assert_eq!(
        cli(
            &temp,
            &[
                "download",
                "https://live.bilibili.com/6",
                "--live-duration",
                "0"
            ]
        )
        .status
        .code(),
        Some(2)
    );
    assert!(!temp.path().join("check.db").exists());
}

#[test]
fn bilibili_cli_formats_and_tracing_hide_temporary_paths() {
    for host in ["edge.bilivideo.com", "upos-hz-mirrorakam.akamaized.net"] {
        let tmp = format!("https://{host}/do-not-retain/file.m4s?x=private");
        let mut f = MediaFormat::new("video", "mp4", MediaKind::Video, Protocol::Direct);
        f.url = Some(MediaUrl::parse(&tmp).unwrap());
        assert!(f.redacted().url.is_none());
        for printed in [
            savor_domain::redaction::redact_url(&tmp),
            savor_domain::observability::sanitize_url_for_tracing(&tmp),
        ] {
            assert!(!printed.contains("do-not-retain") && !printed.contains(host));
        }
    }
}

#[test]
#[ignore = "requer a sala pública do Bilibili no ar"]
fn bilibili_cli_live_does_not_store_cdn_addresses() {
    let temp = tempfile::tempdir().unwrap();
    let r = cli(
        &temp,
        &[
            "download",
            "https://live.bilibili.com/6?x=do-not-retain",
            "-o",
            "out",
            "--format",
            "best",
            "--live-duration",
            "6",
            "--json",
        ],
    );
    assert!(r.status.success());
    let db = std::fs::read(temp.path().join("check.db")).unwrap();
    let text = String::from_utf8_lossy(&db);
    assert!(!text.contains("bilivideo.com") && !text.contains("do-not-retain"));
    let out = temp.path().join("out");
    assert!(!out.join(".savor-staging").exists());
    assert_eq!(std::fs::read_dir(out).unwrap().count(), 1);
}

#[test]
#[ignore = "requer uma lista pública com partes em BILIBILI_PUBLIC_LIST e FFmpeg"]
fn bilibili_cli_plans_all_available_parts_after_missing_items() {
    let temp = tempfile::tempdir().unwrap();
    let list = std::env::var("BILIBILI_PUBLIC_LIST").unwrap();
    let r = cli(&temp, &["download", &list, "--dry-run", "--json"]);
    assert!(r.status.success());
    let warnings = String::from_utf8_lossy(&r.stderr);
    assert!(warnings.contains("1 sem ID") && warnings.contains("indisponível"));
    let mut keys = std::collections::HashSet::new();
    for row in String::from_utf8(r.stdout).unwrap().lines() {
        let v: Value = serde_json::from_str(row).unwrap();
        let p = &v["plan"];
        assert!(keys.insert(
            p["resource_identity"]["content_id"]
                .as_str()
                .unwrap()
                .to_owned()
        ));
        let tracks = p["selected_formats"].as_array().unwrap();
        assert!(
            tracks.len() == 2
                || (tracks.len() == 1
                    && tracks[0]["format_id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("mp4-"))
                    && tracks[0]["acodec"].is_string())
        );
        assert!(tracks.iter().all(|t| t["url"].is_null()));
    }
    assert_eq!(keys.len(), 38);
    assert!(!temp.path().join("check.db").exists());
}
