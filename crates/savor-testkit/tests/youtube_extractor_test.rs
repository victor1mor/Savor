#![deny(unsafe_code)]

use std::fs;
use std::path::PathBuf;

use savor_domain::errors::ExtractError;
use savor_domain::media::{DrmType, MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest,
};
use savor_extractors::YouTubeExtractor;

struct FixtureHttp {
    body: Vec<u8>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FixtureHttp {
    async fn get(
        &self,
        _request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body: self.body.clone(),
            final_url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
        })
    }
}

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

#[test]
fn test_youtube_matching_positives_and_negatives() {
    let extractor = YouTubeExtractor::new();

    // Positivos — Padrões e variações oficiais
    let positives = vec![
        (
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        (
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        (
            "https://youtube.com/watch?v=dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        ("https://youtu.be/dQw4w9WgXcQ", MatchScore::Exact(100)),
        (
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        (
            "https://www.youtube.com/live/dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        (
            "https://www.youtube.com/embed/dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        (
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            MatchScore::Exact(100),
        ),
        (
            "https://www.youtube.com/playlist?list=PLrEnWoR732-BtG1kJpG1x9t_l5y7XbS0Z",
            MatchScore::Exact(100),
        ),
        (
            "https://www.youtube.com/@RickAstleyYT/videos",
            MatchScore::High(90),
        ),
        (
            "https://www.youtube.com/channel/UCuAXFkgsw1L7xaCfnd5JJOw",
            MatchScore::High(90),
        ),
        ("https://www.youtube.com/c/RickAstley", MatchScore::High(90)),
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

    // Negativos — Outras plataformas ou URLs fraudulentas
    let negatives = vec![
        "https://vimeo.com/12345678",
        "https://fakeyoutube.com/watch?v=dQw4w9WgXcQ",
        "https://example.com/youtube.com",
        "https://dailymotion.com/video/x7tgad0",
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
fn test_youtube_offline_parsing_regular_video() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("player_regular_video.json");

    assert!(
        fixture_path.exists(),
        "Fixture player_regular_video.json deve existir"
    );

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ").expect("URL canônica");

    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de player_regular_video deve ser bem-sucedido");

    assert_eq!(resource.identity.platform_id.as_str(), "youtube");
    assert_eq!(resource.identity.extractor_id.as_str(), "youtube");
    assert_eq!(resource.identity.content_id.as_str(), "dQw4w9WgXcQ");
    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(
        resource.title,
        "Rick Astley - Never Gonna Give You Up (Official Music Video)"
    );

    let creator = resource.creator.expect("Creator deve estar preenchido");
    assert_eq!(creator.name, "Rick Astley");
    assert_eq!(creator.id.as_deref(), Some("UCuAXFkgsw1L7xaCfnd5JJOw"));

    // Formatos multiplexados e adaptativos
    assert!(
        resource.formats.len() >= 7,
        "Deveria ter pelo menos 7 formatos"
    );
    let has_1080p_avc = resource
        .formats
        .iter()
        .any(|f| f.format_id == "137" && f.quality_label.as_deref() == Some("1080p"));
    let has_opus_audio = resource
        .formats
        .iter()
        .any(|f| f.format_id == "251" && f.media_kind == MediaKind::Audio);
    assert!(has_1080p_avc, "Deve conter formato 1080p itag 137");
    assert!(has_opus_audio, "Deve conter áudio Opus itag 251");

    // Miniaturas
    assert_eq!(resource.thumbnails.len(), 4);

    // Legendas
    assert_eq!(resource.subtitles.len(), 2);
    let en_sub = resource
        .subtitles
        .iter()
        .find(|s| s.language == "en")
        .expect("Legenda em inglês");
    assert!(!en_sub.is_auto_generated);
    let pt_sub = resource
        .subtitles
        .iter()
        .find(|s| s.language == "pt")
        .expect("Legenda em português");
    assert!(pt_sub.is_auto_generated);

    // Sem DRM
    assert!(!resource.drm.is_protected);
}

#[test]
fn test_youtube_golden_resource_comparison() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("player_regular_video.json");
    let golden_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("golden_regular_video.json");

    assert!(golden_path.exists(), "Golden fixture deve existir");

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ").expect("URL canônica");

    let parsed_resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de player_regular_video");

    let golden_str = fs::read_to_string(&golden_path).expect("Ler golden fixture");
    let golden_resource: ResolvedResource =
        serde_json::from_str(&golden_str).expect("Parse golden resource");

    assert_eq!(parsed_resource.identity, golden_resource.identity);
    assert_eq!(parsed_resource.title, golden_resource.title);
    assert_eq!(parsed_resource.creator, golden_resource.creator);
    assert_eq!(parsed_resource.formats.len(), golden_resource.formats.len());
    assert_eq!(
        parsed_resource.thumbnails.len(),
        golden_resource.thumbnails.len()
    );
    assert_eq!(
        parsed_resource.subtitles.len(),
        golden_resource.subtitles.len()
    );
    assert_eq!(parsed_resource.drm, golden_resource.drm);
}

#[test]
fn test_youtube_offline_parsing_shorts() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("player_shorts.json");

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture Shorts");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/shorts/short123456").expect("URL canônica");

    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de Shorts");

    assert_eq!(resource.identity.content_id.as_str(), "short123456");
    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(resource.title, "Epic Vertical Short");

    let video_fmt = resource
        .formats
        .iter()
        .find(|f| f.format_id == "137")
        .expect("Formato 137");
    let res = video_fmt.resolution.as_ref().expect("Resolução vertical");
    assert_eq!(res.width, 1080);
    assert_eq!(res.height, 1920);
}

#[test]
fn test_youtube_offline_parsing_age_restricted() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("player_age_restricted.json");

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture Age Restricted");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=agegate1234").expect("URL canônica");

    let result = extractor.parse_player_response(&json, &canonical);
    assert!(result.is_err(), "Age restriction deve resultar em erro");

    match result.unwrap_err() {
        ExtractError::AuthenticationRequired(msg) => {
            assert!(
                msg.contains("Age-Gate") || msg.contains("age") || msg.contains("idade"),
                "Mensagem de erro deve indicar restrição de idade: {msg}"
            );
        }
        err => panic!("Esperado AuthenticationRequired, obtido: {err:?}"),
    }
}

#[test]
fn test_youtube_offline_parsing_drm_protected() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("player_drm_protected.json");

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture DRM");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=drmvideo123").expect("URL canônica");

    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de metadados de vídeo com DRM");

    assert!(
        resource.drm.is_protected,
        "DRM deve ser sinalizado como protegido"
    );
    assert_eq!(resource.drm.drm_type, DrmType::Widevine);
}

#[test]
fn test_youtube_offline_parsing_playlist() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("browse_playlist.json");

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture Playlist");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical = CanonicalUrl::parse(
        "https://www.youtube.com/playlist?list=PLrEnWoR732-BtG1kJpG1x9t_l5y7XbS0Z",
    )
    .expect("URL canônica");

    let resource = extractor
        .parse_browse_response(&json, &canonical)
        .expect("Parsing de Playlist");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.title, "Rick Astley - Greatest Hits");
    assert_eq!(resource.children.len(), 2, "Deveria conter 2 vídeos filhos");
    assert_eq!(
        resource.children[0].identity.content_id.as_str(),
        "dQw4w9WgXcQ"
    );
    assert_eq!(
        resource.children[1].identity.content_id.as_str(),
        "yPYZpwSpKmA"
    );
}

#[tokio::test]
async fn test_youtube_refresh_media_url_contract() {
    let extractor = YouTubeExtractor::new();
    let player = fs::read_to_string(
        get_workspace_root().join("fixtures/extractors/youtube/player_regular_video.json"),
    )
    .expect("Ler fixture do player");
    let http = FixtureHttp {
        body: format!("<script>var ytInitialPlayerResponse = {player};</script>").into_bytes(),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("youtube").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("youtube").unwrap(),
        savor_domain::identifiers::ContentId::parse("dQw4w9WgXcQ").unwrap(),
    );
    let expired_url = MediaUrl::parse("https://rr1---sn-4g5ednls.googlevideo.com/videoplayback?expire=1700000000&id=dQw4w9WgXcQ&itag=18").unwrap();

    let request = RefreshRequest::new(identity, expired_url, "18");
    let refreshed = extractor
        .refresh_media_url(ctx, request)
        .await
        .expect("Renovação de URL");

    assert!(refreshed.media_url.as_str().contains("expire=1723737600"));
    assert_eq!(
        refreshed.headers.get("Referer").map(String::as_str),
        Some("https://www.youtube.com/")
    );
}

#[test]
fn test_youtube_offline_parsing_live_stream() {
    let extractor = YouTubeExtractor::new();
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join("player_live_stream.json");

    assert!(
        fixture_path.exists(),
        "Fixture player_live_stream.json deve existir"
    );

    let fixture_str = fs::read_to_string(&fixture_path).expect("Ler fixture Live Stream");
    let json: serde_json::Value = serde_json::from_str(&fixture_str).expect("Parse JSON");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/live/live1234567").expect("URL canônica");

    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de Live Stream");

    assert_eq!(resource.kind, MediaKind::LiveStream);
    assert_eq!(resource.title, "NASA Live: Official Stream");
    assert_eq!(resource.identity.content_id.as_str(), "live1234567");

    let has_hls = resource
        .formats
        .iter()
        .any(|f| f.format_id == "hls-manifest" && f.protocol == Protocol::Hls);
    let has_dash = resource
        .formats
        .iter()
        .any(|f| f.format_id == "dash-manifest" && f.protocol == Protocol::Dash);

    assert!(has_hls, "Live Stream deve conter manifesto HLS");
    assert!(has_dash, "Live Stream deve conter manifesto DASH");
}
