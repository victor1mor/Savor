#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use savor_domain::errors::ExtractError;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{Extractor, MatchScore};
use savor_extractors::PornhubExtractor;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

fn load_fixture(filename: &str) -> String {
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("pornhub")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    fs::read_to_string(&fixture_path).expect("Ler fixture")
}

#[test]
fn test_pornhub_matching_positives_and_negatives() {
    let extractor = PornhubExtractor::new();

    let positives = vec![
        (
            "https://www.pornhub.com/view_video.php?viewkey=ph6000000000000",
            MatchScore::Exact(100),
        ),
        (
            "https://www.pornhub.com/embed/ph6000000000000",
            MatchScore::Exact(100),
        ),
        (
            "https://www.pornhub.com/album/1234567",
            MatchScore::Exact(100),
        ),
    ];

    for (url_str, expected_score) in positives {
        let canonical = CanonicalUrl::parse(url_str)
            .unwrap_or_else(|_| panic!("URL válida para teste: {url_str}"));
        let score = extractor.matches(&canonical);
        assert_eq!(
            score, expected_score,
            "MatchScore incorreto para positive URL: {url_str}"
        );
    }

    let negatives = vec![
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://example.com/unsupported",
    ];

    for url_str in negatives {
        let canonical = CanonicalUrl::parse(url_str)
            .unwrap_or_else(|_| panic!("URL válida para teste: {url_str}"));
        let score = extractor.matches(&canonical);
        assert_eq!(
            score,
            MatchScore::None,
            "Deveria retornar MatchScore::None para negative URL: {url_str}"
        );
    }
}

#[test]
fn test_pornhub_offline_extraction_and_golden() {
    let extractor = PornhubExtractor::new();
    let payload = load_fixture("fixture_success.json");
    let json: serde_json::Value = serde_json::from_str(&payload).expect("Parse JSON");

    let canonical =
        CanonicalUrl::parse("https://www.pornhub.com/view_video.php?viewkey=ph6000000000000")
            .expect("Parse URL");

    let res = extractor
        .parse_json(&json, &canonical)
        .expect("Extração bem-sucedida");
    assert!(!res.title.is_empty());
    assert!(!res.formats.is_empty());
}

#[test]
fn test_pornhub_drm_and_error_handling() {
    let extractor = PornhubExtractor::new();

    // DRM Check
    let drm_payload = load_fixture("drm_protected.json");
    let drm_json: serde_json::Value = serde_json::from_str(&drm_payload).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.pornhub.com/view_video.php?viewkey=ph6000000000000")
            .expect("Parse URL");

    let err = extractor
        .parse_json(&drm_json, &canonical)
        .expect_err("Deveria falhar com DRM");
    assert!(matches!(err, ExtractError::DrmProtected(_)));

    // Not Found Check
    let not_found_payload = load_fixture("error_not_found.json");
    let not_found_json: serde_json::Value =
        serde_json::from_str(&not_found_payload).expect("Parse JSON");

    let err_nf = extractor
        .parse_json(&not_found_json, &canonical)
        .expect_err("Deveria falhar com NotFound");
    assert!(matches!(err_nf, ExtractError::ExtractionFailed(_)));
}
