#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::policies::{FormatPolicy, PostProcessingStep};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest,
};
use savor_extractors::instagram::{media_id_to_shortcode, shortcode_to_media_id};
use savor_extractors::InstagramExtractor;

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

fn load_fixture_bytes(filename: &str) -> Vec<u8> {
    let path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("instagram")
        .join(filename);
    fs::read(&path).expect("Ler fixture")
}

#[test]
fn test_instagram_matching_positives_and_negatives() {
    let extractor = InstagramExtractor::new();

    let positives = vec![
        (
            "https://www.instagram.com/p/C1a2B3c4D5E/",
            MatchScore::Exact(100),
        ),
        (
            "https://instagram.com/p/C1a2B3c4D5E",
            MatchScore::Exact(100),
        ),
        (
            "https://m.instagram.com/p/C1a2B3c4D5E/",
            MatchScore::Exact(100),
        ),
        ("https://instagr.am/p/C1a2B3c4D5E", MatchScore::Exact(100)),
        ("https://ig.me/C1a2B3c4D5E", MatchScore::Exact(100)),
        (
            "https://www.instagram.com/reel/C8x9y0z1A2B/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.instagram.com/reels/C8x9y0z1A2B/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.instagram.com/tv/B_igtvSample/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.instagram.com/stories/sampleuser/3278912345678901234/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.instagram.com/stories/sampleuser/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.instagram.com/stories/highlights/17923456789012345/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.instagram.com/p/C1a2B3c4D5E/embed/captioned/",
            MatchScore::Exact(100),
        ),
        ("https://www.instagram.com/natgeo/", MatchScore::High(90)),
        ("https://instagram.com/rust_dev", MatchScore::High(90)),
    ];

    for (url_str, expected_score) in positives {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica válida");
        let score = extractor.matches(&canonical);
        assert_eq!(
            score, expected_score,
            "Pontuação incorreta para URL positiva: {url_str}"
        );
        assert!(score.is_match(), "Deveria dar match: {url_str}");
    }

    let negatives = vec![
        "https://facebook.com/p/C1a2B3c4D5E",
        "https://fakeinstagram.com/p/C1a2B3c4D5E",
        "https://tiktok.com/@user/video/12345",
        "https://example.com/instagram.com",
        "https://youtube.com/watch?v=dQw4w9WgXcQ",
    ];

    for url_str in negatives {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica válida");
        let score = extractor.matches(&canonical);
        assert_eq!(
            score,
            MatchScore::None,
            "Não deveria dar match em URL negativa: {url_str}"
        );
        assert!(!score.is_match());
    }
}

#[test]
fn test_instagram_shortcode_and_media_id_bidirectional_conversion() {
    let test_cases = vec![
        (3278912345678901234u64, "C2BCWft1W_y"),
        (693502597263588064u64, "mf0PAYtPrg"),
        (2913440072144448240u64, "Chunk8-jurw"),
        (1455920561485265648u64, "BQ0eAlwhDrw"),
        (42u64, "q"),
        (0u64, "A"),
    ];

    for (media_id, expected_shortcode) in test_cases {
        let converted_shortcode = media_id_to_shortcode(media_id);
        assert_eq!(
            converted_shortcode, expected_shortcode,
            "Falha ao converter Media ID {media_id} para shortcode"
        );

        let decoded_id = shortcode_to_media_id(&converted_shortcode)
            .expect("Decodificação de shortcode deve funcionar");
        assert_eq!(
            decoded_id, media_id,
            "Falha no round-trip de decodificação do shortcode {converted_shortcode}"
        );
    }

    // Shortcode longo (>28 caracteres) representa post privado no Instagram
    let private_sc = "Chunk8-jurw1234567890123456789012345678";
    assert_eq!(
        shortcode_to_media_id(private_sc),
        Some(2913440072144448240u64)
    );
}

#[test]
fn test_instagram_offline_parsing_single_image() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("post_single_image.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").expect("URL canônica");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de post_single_image deve ser bem-sucedido");

    assert_eq!(resource.identity.platform_id.as_str(), "instagram");
    assert_eq!(resource.identity.extractor_id.as_str(), "instagram");
    assert_eq!(resource.identity.content_id.as_str(), "mf0PAYtPrg");
    assert_eq!(resource.kind, MediaKind::Image);
    assert!(resource.title.contains("Back on ISS, life is good."));

    let creator = resource.creator.expect("Creator deve estar preenchido");
    assert_eq!(creator.name, "iss");
    assert_eq!(creator.id.as_deref(), Some("17841400401684895"));
    assert_eq!(
        creator.url.as_ref().map(|u| u.as_str()),
        Some("https://www.instagram.com/iss/")
    );

    assert_eq!(resource.formats.len(), 1);
    assert_eq!(resource.formats[0].format_id, "image-640x640");
    assert_eq!(resource.formats[0].ext, "jpg");
    assert_eq!(resource.formats[0].protocol, Protocol::Direct);
    let res = resource.formats[0].resolution.as_ref().expect("Resolução");
    assert_eq!(res.width, 640);
    assert_eq!(res.height, 640);

    assert_eq!(resource.thumbnails.len(), 1);
    assert_eq!(resource.thumbnails[0].id.as_deref(), Some("display_url"));
    assert!(!resource.drm.is_protected);
}

#[test]
fn test_instagram_golden_single_image_comparison() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("post_single_image.json");
    let golden_bytes = load_fixture_bytes("golden_single_image.json");

    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").expect("URL canônica");

    let parsed_resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de post_single_image");

    let golden_resource: ResolvedResource =
        serde_json::from_slice(&golden_bytes).expect("Parse golden resource");

    assert_eq!(parsed_resource.identity, golden_resource.identity);
    assert_eq!(parsed_resource.title, golden_resource.title);
    assert_eq!(parsed_resource.creator, golden_resource.creator);
    assert_eq!(parsed_resource.formats, golden_resource.formats);
    assert_eq!(parsed_resource.thumbnails, golden_resource.thumbnails);
    assert_eq!(parsed_resource.drm, golden_resource.drm);
}

#[test]
fn test_instagram_offline_parsing_single_video() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("post_single_video.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/aye83DjauH/").expect("URL canônica");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de post_single_video");

    assert_eq!(resource.identity.content_id.as_str(), "aye83DjauH");
    assert_eq!(resource.kind, MediaKind::Video);
    assert!(resource.title.contains("This is a video"));

    let creator = resource.creator.expect("Creator");
    assert_eq!(creator.name, "naomipq");

    assert!(!resource.formats.is_empty());
    let best_video = &resource.formats[0];
    assert_eq!(best_video.ext, "mp4");
    assert_eq!(best_video.vcodec.as_deref(), Some("h264"));
}

#[test]
fn test_instagram_offline_parsing_carousel_sidecar() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("post_carousel_sidecar.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/BQ0eAlwhDrw/").expect("URL canônica");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de post_carousel_sidecar");

    assert_eq!(resource.kind, MediaKind::Gallery);
    assert_eq!(resource.identity.content_id.as_str(), "BQ0eAlwhDrw");
    assert!(resource.title.contains("Surprise!"));

    assert_eq!(resource.children.len(), 3);
    assert_eq!(
        resource.children[0].identity.content_id.as_str(),
        "BQ0dSaohpPW"
    );
    assert_eq!(resource.children[0].kind, MediaKind::Video);
    assert_eq!(resource.children[0].formats[0].format_id, "mp4-640x640");

    assert_eq!(
        resource.children[1].identity.content_id.as_str(),
        "BQ0dTpOhuHT"
    );
    assert_eq!(resource.children[1].kind, MediaKind::Video);

    assert_eq!(
        resource.children[2].identity.content_id.as_str(),
        "BQ0dT7RBFeF"
    );
    assert_eq!(resource.children[2].kind, MediaKind::Video);
}

#[test]
fn test_instagram_golden_carousel_sidecar_comparison() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("post_carousel_sidecar.json");
    let golden_bytes = load_fixture_bytes("golden_carousel_sidecar.json");

    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/BQ0eAlwhDrw/").expect("URL canônica");

    let parsed_resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de post_carousel_sidecar");

    let golden_resource: ResolvedResource =
        serde_json::from_slice(&golden_bytes).expect("Parse golden resource");

    assert_eq!(parsed_resource.identity, golden_resource.identity);
    assert_eq!(parsed_resource.kind, golden_resource.kind);
    assert_eq!(parsed_resource.title, golden_resource.title);
    assert_eq!(
        parsed_resource.children.len(),
        golden_resource.children.len()
    );
    for (actual, expected) in parsed_resource
        .children
        .iter()
        .zip(golden_resource.children.iter())
    {
        assert_eq!(actual.identity, expected.identity);
        assert_eq!(actual.formats, expected.formats);
    }
}

#[test]
fn test_instagram_offline_parsing_reel() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("reel_video.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/reel/DgLBIFYxY4O/").expect("URL canônica");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de reel_video");

    assert_eq!(resource.identity.content_id.as_str(), "DgLBIFYxY4O");
    assert_eq!(resource.kind, MediaKind::Video);
    assert!(resource.title.contains("teefies"));

    let has_hd_video_no_audio = resource.formats.iter().any(|f| {
        f.media_kind == MediaKind::Video
            && f.ext == "mp4"
            && f.resolution == Some(Resolution::new(720, 1280))
            && f.vcodec.is_some()
            && f.acodec.is_none()
            && f.bitrate.is_some()
    });
    assert!(
        has_hd_video_no_audio,
        "Reel deve conter formato de vídeo DASH 720x1280 sem som"
    );

    let has_dash_audio = resource.formats.iter().any(|f| {
        f.media_kind == MediaKind::Audio
            && f.ext == "m4a"
            && f.vcodec.is_none()
            && f.acodec.is_some()
            && f.bitrate.is_some()
    });
    assert!(
        has_dash_audio,
        "Reel deve conter formato de áudio m4a separado"
    );

    let (selected, steps) = savor_core::execution::select_plan_for_resource(
        &resource,
        &FormatPolicy::BestQuality,
        true,
    )
    .expect("select_plan_for_resource deve selecionar plano com merge");
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].media_kind, MediaKind::Video);
    assert_eq!(selected[0].resolution, Some(Resolution::new(720, 1280)));
    assert!(selected[0].acodec.is_none());
    assert_eq!(selected[1].media_kind, MediaKind::Audio);
    assert_eq!(selected[1].ext, "m4a");
    assert!(selected[1].vcodec.is_none());
    assert!(selected[1].acodec.is_some());
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
}

#[test]
fn test_instagram_offline_dash_drm_content_protection_rejected() {
    let extractor = InstagramExtractor::new();
    let drm_mpd = r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S">
  <Period id="0">
    <AdaptationSet id="0" contentType="video">
      <ContentProtection schemeIdUri="urn:uuid:edef8ba7-79a6-4ace-a3c8-27dcd51d21ed"/>
      <Representation id="v1" bandwidth="1500000" codecs="avc1.64001f" mimeType="video/mp4" width="720" height="1280">
        <BaseURL>https://cdn.example.com/video.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let payload = serde_json::json!({
        "data": {
            "xig_polaris_media": {
                "if_not_gated_logged_out": {
                    "code": "DgLBIFYxY4O",
                    "media_type": 2,
                    "has_audio": false,
                    "video_dash_manifest": drm_mpd
                }
            }
        }
    });
    let canonical = CanonicalUrl::parse("https://www.instagram.com/reel/DgLBIFYxY4O/").unwrap();
    let err = extractor
        .parse_media_info_response(&payload, &canonical)
        .expect_err("MPD com ContentProtection DRM deve ser recusado");
    assert!(
        matches!(err, ExtractError::DrmProtected(_)),
        "Esperado DrmProtected, obtido: {err:?}"
    );
}

#[test]
fn test_instagram_offline_parsing_profile_feed() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("profile_feed.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical = CanonicalUrl::parse("https://www.instagram.com/natgeo/").expect("URL canônica");

    let resource = extractor
        .parse_profile_response(&json, &canonical)
        .expect("Parsing de profile_feed");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.identity.content_id.as_str(), "natgeo");
    assert!(resource.title.contains("National Geographic"));
    assert_eq!(resource.children.len(), 2);
}

#[test]
fn test_instagram_offline_parsing_stories() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("stories_user.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/stories/sampleuser/").expect("URL canônica");

    let resource = extractor
        .parse_stories_response(&json, &canonical)
        .expect("Parsing de stories_user");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.identity.content_id.as_str(), "sampleuser");
    assert_eq!(resource.children.len(), 2);
    assert_eq!(resource.children[0].kind, MediaKind::Image);
    assert_eq!(resource.children[1].kind, MediaKind::Video);
}

#[test]
fn test_instagram_offline_parsing_checkpoint_error() {
    let extractor = InstagramExtractor::new();
    let fixture_bytes = load_fixture_bytes("error_login_required.json");
    let json: serde_json::Value = serde_json::from_slice(&fixture_bytes).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").expect("URL canônica");

    let result = extractor.parse_media_info_response(&json, &canonical);
    match result.expect_err("Checkpoint deve resultar em erro") {
        ExtractError::AuthenticationRequired(msg) => {
            assert!(msg.contains("checkpoint") || msg.contains("Autenticação"));
        }
        err => panic!("Esperado AuthenticationRequired, obtido: {err:?}"),
    }
}

struct MockInstagramHttp {
    get_responses: Mutex<Vec<(String, ExtractorHttpResponse)>>,
    post_responses: Mutex<Vec<ExtractorHttpResponse>>,
    recorded_gets: Mutex<Vec<ExtractorHttpRequest>>,
    recorded_posts: Mutex<Vec<ExtractorHttpRequest>>,
}

impl MockInstagramHttp {
    fn new() -> Self {
        Self {
            get_responses: Mutex::new(Vec::new()),
            post_responses: Mutex::new(Vec::new()),
            recorded_gets: Mutex::new(Vec::new()),
            recorded_posts: Mutex::new(Vec::new()),
        }
    }

    fn push_get(&self, resp: ExtractorHttpResponse) {
        let url = resp.final_url.clone();
        self.get_responses.lock().unwrap().push((url, resp));
    }

    fn push_post(&self, resp: ExtractorHttpResponse) {
        self.post_responses.lock().unwrap().push(resp);
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for MockInstagramHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.recorded_gets.lock().unwrap().push(request.clone());
        let mut queue = self.get_responses.lock().unwrap();
        if queue.is_empty() {
            return Err(ExtractError::ExtractionFailed(format!(
                "GET inesperado para {}",
                request.url
            )));
        }
        Ok(queue.remove(0).1)
    }

    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.recorded_posts.lock().unwrap().push(request.clone());
        let mut queue = self.post_responses.lock().unwrap();
        if queue.is_empty() {
            return Err(ExtractError::ExtractionFailed(format!(
                "POST inesperado para {}",
                request.url
            )));
        }
        Ok(queue.remove(0))
    }
}

fn make_response(
    status_code: u16,
    final_url: &str,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code,
        headers,
        body,
        final_url: final_url.to_string(),
    }
}

#[tokio::test]
async fn test_instagram_resolve_online_graphql_success_and_headers() {
    let extractor = InstagramExtractor::try_new().expect("InstagramExtractor");
    let http = MockInstagramHttp::new();

    let mut home_headers = BTreeMap::new();
    home_headers.insert(
        "set-cookie".to_string(),
        "csrftoken=mock_csrf_123; Path=/; Secure\nmid=mock_mid_456; Path=/".to_string(),
    );
    let home_html = br#"<html><script id="__eqmc">{"l":"mock_lsd_789"}</script></html>"#.to_vec();
    http.push_get(make_response(
        200,
        "https://www.instagram.com/",
        home_headers,
        home_html,
    ));

    let gql_body = load_fixture_bytes("post_single_image.json");
    http.push_post(make_response(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        gql_body,
    ));

    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let resource = extractor
        .resolve(
            ExtractContext {
                user_agent: Some("Savor/1.0"),
                http: &http,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect("Resolução GraphQL deve funcionar");

    assert_eq!(resource.identity.content_id.as_str(), "mf0PAYtPrg");
    assert_eq!(resource.kind, MediaKind::Image);
    assert_eq!(resource.formats[0].format_id, "image-640x640");

    let posts = http.recorded_posts.lock().unwrap();
    assert_eq!(posts.len(), 1);
    let post = &posts[0];
    assert_eq!(post.url, "https://www.instagram.com/api/graphql");
    assert_eq!(post.headers.get("x-ig-app-id").unwrap(), "936619743392459");
    assert_eq!(post.headers.get("x-asbd-id").unwrap(), "359341");
    assert_eq!(post.headers.get("x-ig-www-claim").unwrap(), "0");
    assert_eq!(
        post.headers.get("origin").unwrap(),
        "https://www.instagram.com"
    );
    assert_eq!(
        post.headers.get("x-fb-friendly-name").unwrap(),
        "PolarisLoggedOutDesktopWWWPostRootContentQuery"
    );
    assert_eq!(post.headers.get("x-csrftoken").unwrap(), "mock_csrf_123");
    assert_eq!(post.headers.get("x-fb-lsd").unwrap(), "mock_lsd_789");
    assert_eq!(
        post.headers.get("x-requested-with").unwrap(),
        "XMLHttpRequest"
    );
    assert_eq!(
        post.headers.get("referer").unwrap(),
        "https://www.instagram.com/p/mf0PAYtPrg/"
    );
    let cookie = post.headers.get("cookie").unwrap();
    assert!(cookie.contains("csrftoken=mock_csrf_123"));
    assert!(cookie.contains("mid=mock_mid_456"));

    let body_str = String::from_utf8(post.body.clone().unwrap()).unwrap();
    assert!(body_str.contains("lsd=mock_lsd_789"));
    assert!(body_str.contains("doc_id=27130156389949648"));
    assert!(body_str.contains("PolarisLoggedOutDesktopWWWPostRootContentQuery"));
    assert!(body_str.contains("693502597263588064"));
}

#[tokio::test]
async fn test_instagram_resolve_fallback_data_sjs() {
    let extractor = InstagramExtractor::try_new().expect("InstagramExtractor");
    let http = MockInstagramHttp::new();

    // 1. GET / sem LSD nem cookies
    http.push_get(make_response(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    // 2. POST /api/graphql devolve HTML em vez de JSON
    http.push_post(make_response(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        b"<!DOCTYPE html><html></html>".to_vec(),
    ));
    // 3. Fallback GET /p/mf0PAYtPrg/ com <script data-sjs>
    let fixture: serde_json::Value =
        serde_json::from_slice(&load_fixture_bytes("post_single_image.json")).unwrap();
    let sjs_payload = serde_json::json!({
        "require": [["ScheduledServerJS", "handle", null, [{
            "__bbox": {
                "require": [[
                    "RelayPrefetchedStreamCache",
                    "next",
                    [],
                    ["query", { "__bbox": { "result": fixture } }]
                ]]
            }
        }]]]
    });
    let fallback_html = format!(
        r#"<html><script type="application/json" data-sjs>{}</script></html>"#,
        sjs_payload
    );
    http.push_get(make_response(
        200,
        "https://www.instagram.com/p/mf0PAYtPrg/",
        BTreeMap::new(),
        fallback_html.into_bytes(),
    ));

    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let resource = extractor
        .resolve(
            ExtractContext {
                http: &http,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect("Fallback data-sjs deve resolver");

    assert_eq!(resource.identity.content_id.as_str(), "mf0PAYtPrg");
    assert_eq!(resource.kind, MediaKind::Image);
}

#[tokio::test]
async fn test_instagram_resolve_login_redirect_and_rate_limit_and_errors() {
    let extractor = InstagramExtractor::try_new().expect("InstagramExtractor");
    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();

    // 1. Redirecionamento para /accounts/login (limite anônimo)
    let http_login = MockInstagramHttp::new();
    http_login.push_get(make_response(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_login.push_post(make_response(
        200,
        "https://www.instagram.com/accounts/login/?next=%2Fp%2Fmf0PAYtPrg%2F",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    let err = extractor
        .resolve(
            ExtractContext {
                http: &http_login,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
        .expect_err("Redirect de login deve falhar");
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));

    // 2. HTTP 429
    let http_429 = MockInstagramHttp::new();
    http_429.push_get(make_response(
        429,
        "https://www.instagram.com/",
        BTreeMap::new(),
        Vec::new(),
    ));
    let err_429 = extractor
        .resolve(
            ExtractContext {
                http: &http_429,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
        .expect_err("HTTP 429 deve retornar RateLimit");
    match err_429 {
        ExtractError::Core(core_err) => {
            assert_eq!(core_err.category, ErrorCategory::RateLimit);
            assert_eq!(core_err.code.as_str(), "INSTAGRAM_RATE_LIMITED");
            assert!(core_err.retryable);
        }
        other => panic!("Esperado RateLimit, obtido {other:?}"),
    }

    // 3. Acesso anônimo negado (xig_polaris_media: null sem HTTP 404)
    for blocked_url in [
        "https://www.instagram.com/p/mf0PAYtPrg/",
        "https://www.instagram.com/tv/BkfuX9UB-eK/",
        "https://www.instagram.com/marvelskies.fc/reel/CWqAgUZgCku/",
    ] {
        let http_denied = MockInstagramHttp::new();
        http_denied.push_get(make_response(
            200,
            "https://www.instagram.com/",
            BTreeMap::new(),
            b"<html></html>".to_vec(),
        ));
        http_denied.push_post(make_response(
            200,
            "https://www.instagram.com/api/graphql",
            BTreeMap::new(),
            br#"{"data":{"xig_polaris_media":null}}"#.to_vec(),
        ));
        let parsed_url = CanonicalUrl::parse(blocked_url).unwrap();
        let err_denied = extractor
            .resolve(
                ExtractContext {
                    http: &http_denied,
                    ..ExtractContext::default()
                },
                parsed_url,
            )
            .await
            .expect_err("Post não liberado sem login deve falhar");
        match err_denied {
            ExtractError::ExtractionFailed(msg) => {
                assert!(
                    msg.contains("não liberou este post sem login"),
                    "Mensagem deve ser honesta para {blocked_url}, obtido: {msg}"
                );
            }
            other => panic!("Esperado ExtractionFailed, obtido {other:?}"),
        }
    }

    // 3b. HTTP 404 no fallback realmente informa post removido
    let http_404 = MockInstagramHttp::new();
    http_404.push_get(make_response(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_404.push_post(make_response(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_404.push_get(make_response(
        404,
        url.as_str(),
        BTreeMap::new(),
        b"Not Found".to_vec(),
    ));
    let err_404 = extractor
        .resolve(
            ExtractContext {
                http: &http_404,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect_err("HTTP 404 deve falhar");
    match err_404 {
        ExtractError::ExtractionFailed(msg) => {
            assert!(msg.contains("removido"), "Esperado removido no 404: {msg}");
        }
        other => panic!("Esperado ExtractionFailed, obtido {other:?}"),
    }

    // 4. Post privado (shortcode > 28 chars)
    let http_private = MockInstagramHttp::new();
    http_private.push_get(make_response(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_private.push_post(make_response(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        br#"{"data":{"xig_polaris_media":null}}"#.to_vec(),
    ));
    let private_url =
        CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg1234567890123456789012345678/")
            .unwrap();
    let err_private = extractor
        .resolve(
            ExtractContext {
                http: &http_private,
                ..ExtractContext::default()
            },
            private_url,
        )
        .await
        .expect_err("Post privado deve exigir login");
    assert!(matches!(
        err_private,
        ExtractError::AuthenticationRequired(_)
    ));
}

#[tokio::test]
async fn test_instagram_stories_highlights_and_profile_require_login() {
    let extractor = InstagramExtractor::try_new().expect("InstagramExtractor");
    let login_urls = [
        "https://www.instagram.com/stories/instagram/",
        "https://www.instagram.com/stories/instagram/3278912345678901234/",
        "https://www.instagram.com/stories/highlights/17923456789012345/",
        "https://www.instagram.com/instagram/",
    ];

    for raw in login_urls {
        let url = CanonicalUrl::parse(raw).unwrap();
        let err = extractor
            .resolve(ExtractContext::default(), url)
            .await
            .expect_err("Story, destaque e perfil devem recusar sem login");
        assert!(
            matches!(err, ExtractError::AuthenticationRequired(_)),
            "Esperado AuthenticationRequired para {raw}, obtido {err:?}"
        );
    }
}

#[tokio::test]
async fn test_instagram_refresh_media_url_contract() {
    let extractor = InstagramExtractor::try_new().expect("InstagramExtractor");
    let http = MockInstagramHttp::new();
    http.push_get(make_response(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http.push_post(make_response(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        load_fixture_bytes("post_single_image.json"),
    ));

    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("instagram").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("instagram").unwrap(),
        savor_domain::identifiers::ContentId::parse("mf0PAYtPrg").unwrap(),
    );
    let expired_url =
        MediaUrl::parse("https://scontent.cdninstagram.com/v/t51.2885-15/expired.jpg").unwrap();

    let request = RefreshRequest::new(identity, expired_url, "image-640x640");
    let refreshed = extractor
        .refresh_media_url(ctx, request)
        .await
        .expect("Renovação de URL");

    assert!(refreshed
        .media_url
        .as_str()
        .contains("618230168_18549463000013390_7141990324438805164_n.jpg"));
    assert!(refreshed.headers.contains_key("User-Agent"));
    assert_eq!(
        refreshed.headers.get("Referer").map(|s| s.as_str()),
        Some("https://www.instagram.com/")
    );
}
