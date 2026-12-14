#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Cliente VISIONOS do YouTube: alta qualidade sem PO Token (25/11/2026).
//!
//! O VISIONOS entrega URLs diretas sem PO Token e sem desafio JS do player, mas exige a
//! identidade de visitante (`VISITOR_DATA`) lida da página do vídeo.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::ExtractError;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
};
use savor_extractors::YouTubeExtractor;

const VISITOR: &str = "CgtWaXNpdG9yVGVzdGUo%3D%3D";

fn get_workspace_root() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break,
        }
    }
    current
}

fn real_player_fixture() -> Vec<u8> {
    fs::read(get_workspace_root().join("fixtures/extractors/youtube/player_innertube_real.json"))
        .expect("Ler fixture real Innertube")
}

/// Grava os POSTs ao player; a página do vídeo traz (ou não) o `VISITOR_DATA`.
struct VisionHttp {
    page_has_visitor: bool,
    page_available: bool,
    /// Resposta do cliente VISIONOS (client-name 101); os demais recebem a fixture real.
    visionos_body: Vec<u8>,
    posts: Mutex<Vec<ExtractorHttpRequest>>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for VisionHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        if !self.page_available {
            return Ok(ExtractorHttpResponse {
                status_code: 503,
                headers: Default::default(),
                body: Vec::new(),
                final_url: request.url,
            });
        }
        let cfg = if self.page_has_visitor {
            format!(r#"ytcfg.set({{"VISITOR_DATA":"{VISITOR}","INNERTUBE_CLIENT_NAME":"WEB"}});"#)
        } else {
            String::new()
        };
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body: format!("<html><script>{cfg}</script></html>").into_bytes(),
            final_url: request.url,
        })
    }

    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        let is_visionos = request
            .headers
            .get("x-youtube-client-name")
            .map(String::as_str)
            == Some("101");
        let body = if is_visionos {
            self.visionos_body.clone()
        } else {
            real_player_fixture()
        };
        self.posts.lock().unwrap().push(request.clone());
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body,
            final_url: request.url,
        })
    }
}

fn client_body(request: &ExtractorHttpRequest) -> serde_json::Value {
    let body = request.body.as_ref().expect("POST com corpo");
    let json: serde_json::Value = serde_json::from_slice(body).expect("corpo JSON");
    json["context"]["client"].clone()
}

async fn resolve_with(http: &VisionHttp) {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let ctx = ExtractContext {
        http,
        ..ExtractContext::default()
    };
    let url = CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").expect("URL");
    extractor.resolve(ctx, url).await.expect("Resolução");
}

#[tokio::test]
async fn test_visionos_is_first_client_and_carries_visitor_data() {
    let http = VisionHttp {
        page_has_visitor: true,
        page_available: true,
        visionos_body: real_player_fixture(),
        posts: Mutex::new(Vec::new()),
    };
    resolve_with(&http).await;

    let posts = http.posts.lock().unwrap();
    assert_eq!(posts.len(), 1, "VISIONOS com mídia deve bastar");
    let first = &posts[0];
    assert_eq!(first.headers.get("x-youtube-client-name").unwrap(), "101");
    assert_eq!(first.headers.get("x-goog-visitor-id").unwrap(), VISITOR);
    let client = client_body(first);
    assert_eq!(client["clientName"], "VISIONOS");
    assert_eq!(client["visitorData"], VISITOR);
}

#[tokio::test]
async fn test_visionos_login_required_falls_back_to_next_client() {
    let login_required =
        br#"{"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in"}}"#.to_vec();
    let http = VisionHttp {
        page_has_visitor: true,
        page_available: true,
        visionos_body: login_required,
        posts: Mutex::new(Vec::new()),
    };
    resolve_with(&http).await;

    let posts = http.posts.lock().unwrap();
    assert_eq!(
        posts.len(),
        2,
        "VISIONOS recusado → tenta o próximo cliente"
    );
    assert_eq!(
        posts[0].headers.get("x-youtube-client-name").unwrap(),
        "101"
    );
    assert_eq!(posts[1].headers.get("x-youtube-client-name").unwrap(), "92");
}

#[tokio::test]
async fn test_without_visitor_data_request_has_no_visitor_fields() {
    for (page_available, page_has_visitor) in [(true, false), (false, false)] {
        let http = VisionHttp {
            page_has_visitor,
            page_available,
            visionos_body: real_player_fixture(),
            posts: Mutex::new(Vec::new()),
        };
        resolve_with(&http).await;
        let posts = http.posts.lock().unwrap();
        let first = &posts[0];
        assert!(!first.headers.contains_key("x-goog-visitor-id"));
        assert!(client_body(first).get("visitorData").is_none());
    }
}

/// Prova online: vídeo que antes caía para 360p (exigia PO Token) agora sai em alta qualidade.
#[tokio::test]
#[ignore = "acessa o YouTube real"]
async fn youtube_online_visionos_gives_high_quality_without_po_token() {
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=9bZkp7q19f0").expect("URL canônica");
    let resource = savor_core::resolve_resource(&canonical, &savor_config::Config::default())
        .await
        .expect("Resolução online do YouTube");
    let best = resource
        .formats
        .iter()
        .filter(|f| f.url.is_some())
        .filter_map(|f| f.resolution.as_ref().map(|r| r.height))
        .max()
        .unwrap_or(0);
    assert!(
        best >= 1080,
        "Esperado ≥ 1080p com URL direta, obtido {best}p"
    );
    assert!(
        resource.formats.iter().any(|f| f
            .url
            .as_ref()
            .is_some_and(|u| u.as_str().contains("c=VISIONOS"))),
        "As URLs devem vir do cliente VISIONOS"
    );
}

/// Prova online: vídeo "made for kids" (o VISIONOS responde UNPLAYABLE) sai pelo IOS_PRODUCER.
#[tokio::test]
#[ignore = "acessa o YouTube real"]
async fn youtube_online_made_for_kids_gives_high_quality_via_ios_producer() {
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=XqZsoesa55w").expect("URL canônica");
    let resource = savor_core::resolve_resource(&canonical, &savor_config::Config::default())
        .await
        .expect("Resolução online do YouTube");
    let best = resource
        .formats
        .iter()
        .filter(|f| f.url.is_some())
        .filter_map(|f| f.resolution.as_ref().map(|r| r.height))
        .max()
        .unwrap_or(0);
    assert!(
        best >= 720,
        "Esperado ≥ 720p com URL direta, obtido {best}p"
    );
    assert!(
        resource.formats.iter().any(|f| f
            .url
            .as_ref()
            .is_some_and(|u| u.as_str().contains("c=IOS_PRODUCER"))),
        "As URLs devem vir do cliente IOS_PRODUCER"
    );
}
