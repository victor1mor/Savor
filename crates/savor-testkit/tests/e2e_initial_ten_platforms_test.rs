#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Matriz dos 10 sites iniciais do Savor (S0194), SEM rede.
//!
//! Refeito pelo Claude em 30/11/2026. A versão anterior (Gemini, 19/08/2026) simulava o download
//! com `FakeDownloader`/`FakeMediaBackend` e lia fixtures inventadas à mão; isso foi apagado.
//!
//! O que este arquivo confere, para YouTube, Instagram, TikTok, X/Twitter, Facebook, Reddit,
//! Pinterest, Twitch, Vimeo e SoundCloud:
//! 1. o extrator está ligado ao worker real (`savor_core::execution::online_descriptors`);
//! 2. `docs/extractors/health.json` declara o estado do site, com canaries, comando de canary e prova;
//! 3. a prova `docs/provas/<site>.md` existe e cita cada URL de canary;
//! 4. existe teste ao vivo `#[ignore]` `<site>_live_*` em `crates/savor/tests/integration.rs`;
//! 5. cada URL de canary é reconhecida pelo próprio extrator e por nenhum dos outros nove;
//! 6. o parsing offline funciona sobre fixtures gravadas do site real (nenhuma inventada);
//! 7. DRM é recusado (Vimeo: página real com FairPlay; Reddit: MPD sintético, declarado).
//!
//! O download de verdade NÃO é testado aqui: ele roda nos testes `#[ignore]` de cada site
//! (`cargo test --workspace --locked -- --ignored <site>`).

use std::fs;
use std::path::PathBuf;

use savor_domain::errors::ExtractError;
use savor_domain::media::MediaKind;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{Extractor, MatchScore};
use savor_extractors::{
    FacebookExtractor, InstagramExtractor, PinterestExtractor, RedditExtractor,
    SoundCloudExtractor, TikTokExtractor, TwitchExtractor, VimeoExtractor, XTwitterExtractor,
    YouTubeExtractor,
};

/// Os 10 sites iniciais (`30_ROADMAP_100_SITES.md`, linhas 1 a 10):
/// (id do extrator, filtro do teste ao vivo).
const INITIAL_TEN: [(&str, &str); 10] = [
    ("youtube", "youtube"),
    ("instagram", "instagram"),
    ("tiktok", "tiktok"),
    ("x-twitter", "x_twitter"),
    ("facebook", "facebook"),
    ("reddit", "reddit"),
    ("pinterest", "pinterest"),
    ("twitch", "twitch"),
    ("vimeo", "vimeo"),
    ("soundcloud", "soundcloud"),
];

fn workspace_root() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break,
        }
    }
    current
}

/// Lê um arquivo de texto do repositório normalizando CRLF (o Git do Windows pode deixar `\r\n`).
fn read_text(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path)
        .map_err(|e| format!("ler {}: {e}", path.display()))
        .unwrap()
        .replace("\r\n", "\n")
}

fn read_json(relative: &str) -> serde_json::Value {
    serde_json::from_str(&read_text(relative))
        .map_err(|e| format!("JSON {relative}: {e}"))
        .unwrap()
}

fn extractors() -> Vec<Box<dyn Extractor>> {
    vec![
        Box::new(YouTubeExtractor::new()),
        Box::new(InstagramExtractor::new()),
        Box::new(TikTokExtractor::new()),
        Box::new(XTwitterExtractor::new()),
        Box::new(FacebookExtractor::new()),
        Box::new(RedditExtractor::new()),
        Box::new(PinterestExtractor::new()),
        Box::new(TwitchExtractor::new()),
        Box::new(VimeoExtractor::new()),
        Box::new(SoundCloudExtractor::new()),
    ]
}

fn health_entry<'a>(health: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    health["extractors"]
        .as_array()
        .expect("health.json: lista `extractors`")
        .iter()
        .find(|e| e["id"] == id)
        .ok_or_else(|| format!("health.json sem entrada para {id}"))
        .unwrap()
}

fn canary_urls(entry: &serde_json::Value) -> Vec<String> {
    entry["canary_urls"]
        .as_array()
        .map(|urls| {
            urls.iter()
                .map(|u| u.as_str().expect("canary_url é texto").to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn initial_ten_are_wired_to_the_real_worker() {
    let online: Vec<String> = savor_core::execution::online_descriptors()
        .into_iter()
        .map(|d| d.id.as_str().to_string())
        .collect();
    for (id, _) in INITIAL_TEN {
        assert!(
            online.iter().any(|o| o == id),
            "{id} não está em online_descriptors: {online:?}"
        );
    }
}

#[test]
fn initial_ten_have_expected_health_canaries_proof_and_live_tests() {
    let health = read_json("docs/extractors/health.json");
    let live_tests = read_text("crates/savor/tests/integration.rs");

    for (id, live_filter) in INITIAL_TEN {
        let entry = health_entry(&health, id);
        assert_eq!(entry["state"], "stable", "{id}: estado no health.json");
        assert!(
            entry["verified_at"].as_str().is_some_and(|d| !d.is_empty()),
            "{id}: sem verified_at"
        );

        let canaries = canary_urls(entry);
        assert!(!canaries.is_empty(), "{id}: sem canary_urls");

        let expected_command =
            format!("cargo test --workspace --locked -- --ignored {live_filter}");
        assert_eq!(
            entry["canary_command"], expected_command,
            "{id}: canary_command"
        );

        let proof = format!("docs/provas/{id}.md");
        assert_eq!(entry["proof"], proof.as_str(), "{id}: caminho da prova");
        let proof_text = read_text(&proof);
        for url in &canaries {
            assert!(
                proof_text.contains(url.as_str()),
                "{id}: a prova {proof} não cita o canary {url}"
            );
        }

        let live_fn = format!("fn {live_filter}_live_");
        let lines: Vec<&str> = live_tests.lines().collect();
        let mut live_test_count = 0;
        for (index, line) in lines.iter().enumerate() {
            if !line.contains(live_fn.as_str()) {
                continue;
            }
            // Atributos e comentários logo acima da função.
            let attributes: Vec<&str> = lines[..index]
                .iter()
                .rev()
                .map(|l| l.trim())
                .take_while(|l| l.starts_with("#[") || l.starts_with("///"))
                .filter(|l| l.starts_with("#["))
                .collect();
            if !attributes.iter().any(|a| a.ends_with("test]")) {
                continue; // função auxiliar, não é teste
            }
            live_test_count += 1;
            // Teste ao vivo precisa de `#[ignore]`: a rede fica fora do `cargo test` normal.
            assert!(
                attributes.iter().any(|a| a.starts_with("#[ignore")),
                "{id}: teste ao vivo sem #[ignore]: {}",
                line.trim()
            );
        }
        assert!(
            live_test_count > 0,
            "{id}: nenhum teste ao vivo `{live_fn}*` em crates/savor/tests/integration.rs"
        );
    }
}

#[test]
fn every_canary_is_matched_by_its_own_extractor_only() {
    let health = read_json("docs/extractors/health.json");
    let all = extractors();

    for (id, _) in INITIAL_TEN {
        for raw in canary_urls(health_entry(&health, id)) {
            let url = CanonicalUrl::parse(&raw)
                .map_err(|e| format!("{raw}: {e:?}"))
                .unwrap();
            for extractor in &all {
                let other = extractor.descriptor().id.as_str();
                let score = extractor.matches(&url);
                if other == id {
                    assert!(
                        score.is_match(),
                        "{id} não reconhece o próprio canary {raw}"
                    );
                } else {
                    assert_eq!(
                        score,
                        MatchScore::None,
                        "{other} reconhece o canary {raw} de {id}"
                    );
                }
            }
        }
    }
}

#[test]
fn offline_parsing_over_real_recorded_fixtures() {
    // 1. YouTube: resposta real do Innertube, sanitizada (`jNQXAC9IVRw`).
    let yt = YouTubeExtractor::new()
        .parse_player_response(
            &read_json("fixtures/extractors/youtube/player_innertube_real.json"),
            &CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").unwrap(),
        )
        .expect("YouTube parse");
    assert_eq!(yt.title, "Me at the zoo");
    assert!(!yt.formats.is_empty());

    // 2. Instagram: post real sanitizado (`aye83DjauH`).
    let ig = InstagramExtractor::new()
        .parse_media_info_response(
            &read_json("fixtures/extractors/instagram/post_single_video.json"),
            &CanonicalUrl::parse("https://www.instagram.com/p/aye83DjauH/").unwrap(),
        )
        .expect("Instagram parse");
    assert_eq!(ig.kind, MediaKind::Video);
    assert!(!ig.formats.is_empty());

    // 3. TikTok: estado da página real (`7106594312292453675`, canary).
    let tt = TikTokExtractor::new()
        .parse_item_detail_response(
            &read_json("fixtures/extractors/tiktok/video_standard_ssr.json"),
            &CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675")
                .unwrap(),
        )
        .expect("TikTok parse");
    assert_eq!(tt.kind, MediaKind::Video);
    assert!(!tt.formats.is_empty());

    // 4. X/Twitter: resposta real do syndication (`1790637656616943991`, canary).
    let tw = XTwitterExtractor::new()
        .parse_syndication_tweet_response(
            &read_json("fixtures/extractors/x-twitter/tweet_video_single.json"),
            &CanonicalUrl::parse("https://x.com/historyinmemes/status/1790637656616943991")
                .unwrap(),
        )
        .expect("X/Twitter parse");
    assert_eq!(tw.kind, MediaKind::Video);
    assert!(!tw.formats.is_empty());

    // 5. Facebook: blocos reais da página (`10155529876156509`, canary).
    let fb = FacebookExtractor::new()
        .parse_fixture_envelope(
            &read_json("fixtures/extractors/facebook/video_dash_1080p.json"),
            &CanonicalUrl::parse("https://www.facebook.com/cnn/videos/10155529876156509/").unwrap(),
        )
        .expect("Facebook parse");
    assert_eq!(fb.kind, MediaKind::Video);
    assert!(!fb.formats.is_empty());

    // 6. Reddit: JSON real do post (`1cl9h0u`, canary); sem manifesto, cai no arquivo fallback.
    let rd = RedditExtractor::new()
        .parse_post_listing(
            &read_json("fixtures/extractors/reddit/video_hosted_audio.json"),
            &std::collections::BTreeMap::new(),
        )
        .expect("Reddit parse");
    assert_eq!(rd.kind, MediaKind::Video);
    assert!(!rd.formats.is_empty());

    // 7. Pinterest: página real do pin, enxuta (`463237511682560904`, canary).
    let pin = PinterestExtractor::new()
        .parse_pin_page(
            &read_text("fixtures/extractors/pinterest/image_single.html"),
            "463237511682560904",
        )
        .expect("Pinterest parse");
    assert_eq!(pin.kind, MediaKind::Image);
    assert!(!pin.formats.is_empty());

    // 8. Twitch: GraphQL + manifesto mestre reais do VOD `5938473` (canary).
    let twt = TwitchExtractor::new()
        .parse_vod(
            &read_json("fixtures/extractors/twitch/vod_5938473_gql.json"),
            &read_text("fixtures/extractors/twitch/vod_5938473_master.m3u8"),
        )
        .expect("Twitch parse");
    assert_eq!(twt.kind, MediaKind::Video);
    assert!(!twt.formats.is_empty());

    // 9. Vimeo: página real do player + master HLS (`1236237071`, canary).
    let vim_config = VimeoExtractor::player_config_from_html(&read_text(
        "fixtures/extractors/vimeo/public_page.html",
    ))
    .unwrap();
    let vim_master_url = VimeoExtractor::hls_master_url(&vim_config).unwrap();
    let vim_master = read_text("fixtures/extractors/vimeo/public_master.m3u8");
    let vim = VimeoExtractor::new()
        .parse_player_config(
            &vim_config,
            None,
            Some((&vim_master_url, &vim_master)),
            None,
        )
        .expect("Vimeo parse");
    assert_eq!(vim.kind, MediaKind::Video);
    assert!(!vim.formats.is_empty());

    // 10. SoundCloud: página real da faixa + resposta real da API (`mezzo-valzer`, canary).
    let sc_page = read_text("fixtures/extractors/soundcloud/track_public_page.html");
    let sc_hydration = SoundCloudExtractor::hydration_from_html(&sc_page).unwrap();
    let sc_sound = &sc_hydration["sound"];
    let sc_candidate = SoundCloudExtractor::stream_candidates(sc_sound).unwrap()[0].clone();
    let sc_stream =
        read_text("fixtures/extractors/soundcloud/track_public_stream_aac_160k_hls.json");
    let sc_media = SoundCloudExtractor::media_url_from_stream_json(sc_stream.as_bytes()).unwrap();
    let sc = SoundCloudExtractor::new()
        .parse_track(sc_sound, &[(sc_candidate, sc_media)])
        .expect("SoundCloud parse");
    assert_eq!(sc.kind, MediaKind::Audio);
    assert!(!sc.formats.is_empty());
}

#[test]
fn drm_is_refused_not_bypassed() {
    // Vimeo: página real do vídeo oficial `76979871`, cifrado com FairPlay (SAMPLE-AES).
    let vim_config = VimeoExtractor::player_config_from_html(&read_text(
        "fixtures/extractors/vimeo/drm_page.html",
    ))
    .unwrap();
    let vim_master_url = VimeoExtractor::hls_master_url(&vim_config).unwrap();
    let vim = VimeoExtractor::new().parse_player_config(
        &vim_config,
        None,
        Some((
            &vim_master_url,
            &read_text("fixtures/extractors/vimeo/drm_master.m3u8"),
        )),
        Some(&read_text("fixtures/extractors/vimeo/drm_media.m3u8")),
    );
    assert!(matches!(vim, Err(ExtractError::DrmProtected(_))), "{vim:?}");

    // Reddit: o Reddit real não usa DRM. MPD SINTÉTICO com ContentProtection sobre o JSON real.
    let rd_json = read_json("fixtures/extractors/reddit/video_hosted_audio.json");
    let rd_mpd_url = RedditExtractor::manifest_urls(&rd_json).remove(0);
    let rd_drm_mpd = r#"<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S"><Period><AdaptationSet contentType="video" mimeType="video/mp4"><ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation id="v" bandwidth="1000" width="640" height="360"><BaseURL>DASH_360.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
    let rd = RedditExtractor::new().parse_post_listing(
        &rd_json,
        &std::collections::BTreeMap::from([(rd_mpd_url, rd_drm_mpd.to_string())]),
    );
    assert!(matches!(rd, Err(ExtractError::DrmProtected(_))), "{rd:?}");
}
