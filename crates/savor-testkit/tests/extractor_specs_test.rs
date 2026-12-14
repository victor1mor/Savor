#![deny(unsafe_code)]

use std::fs;
use std::path::PathBuf;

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
fn test_youtube_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("youtube.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/youtube.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/youtube.md");

    // 1. Identidade
    assert!(
        content.contains("youtube"),
        "A especificação deve conter o ID 'youtube'"
    );
    assert!(
        content.contains("youtube.com") && content.contains("youtu.be"),
        "A especificação deve listar os domínios do YouTube"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("watch?v=")
            && content.contains("shorts/")
            && content.contains("playlist?list="),
        "A especificação deve cobrir vídeos, shorts e playlists"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video") && content.contains("MediaKind::Playlist"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("Innertube") || content.contains("youtubei"),
        "A especificação deve descrever o fluxo com Innertube"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") && content.contains("DASH"),
        "A especificação deve cobrir manifestos HLS e DASH"
    );
    assert!(
        content.contains("Widevine") && content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("Age-Gate"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_instagram_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("instagram.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/instagram.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/instagram.md");

    // 1. Identidade
    assert!(
        content.contains("instagram"),
        "A especificação deve conter o ID 'instagram'"
    );
    assert!(
        content.contains("instagram.com") && content.contains("instagr.am"),
        "A especificação deve listar os domínios do Instagram"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/p/")
            && content.contains("/reel")
            && content.contains("/stories/")
            && content.contains("/highlights/"),
        "A especificação deve cobrir posts, reels, stories e destaques"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Image")
            && content.contains("MediaKind::Video")
            && content.contains("MediaKind::Gallery"),
        "A especificação deve mapear os tipos para o domínio Savor (Image, Video, Gallery)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("GraphQL") || content.contains("web_info"),
        "A especificação deve descrever o fluxo de resolução via API/GraphQL"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("DASH") || content.contains("MP4"),
        "A especificação deve cobrir formatos de vídeo e manifestos"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_tiktok_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("tiktok.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/tiktok.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/tiktok.md");

    // 1. Identidade
    assert!(
        content.contains("tiktok"),
        "A especificação deve conter o ID 'tiktok'"
    );
    assert!(
        content.contains("tiktok.com")
            && content.contains("vm.tiktok.com")
            && content.contains("vt.tiktok.com"),
        "A especificação deve listar os domínios oficiais do TikTok"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/video/")
            && content.contains("/photo/")
            && content.contains("vm.tiktok.com")
            && content.contains("/music/"),
        "A especificação deve cobrir vídeos, fotos, links curtos e músicas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Gallery")
            && content.contains("MediaKind::Audio"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Gallery, Audio)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("SSR")
            || content.contains("__UNIVERSAL_DATA_FOR_REHYDRATION__")
            || content.contains("item/detail"),
        "A especificação deve descrever o fluxo de resolução via Web API/SSR"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("MP4") || content.contains("playAddr"),
        "A especificação deve cobrir formatos de vídeo e URLs diretas"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_x_twitter_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("x-twitter.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/x-twitter.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/x-twitter.md");

    // 1. Identidade
    assert!(
        content.contains("x-twitter"),
        "A especificação deve conter o ID 'x-twitter'"
    );
    assert!(
        content.contains("twitter.com") && content.contains("x.com"),
        "A especificação deve listar os domínios oficiais do X/Twitter"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/status/")
            && content.contains("/broadcasts/")
            && content.contains("/spaces/")
            && content.contains("t.co"),
        "A especificação deve cobrir tweets, transmissões, spaces e links curtos"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Image")
            && content.contains("MediaKind::Gallery")
            && content.contains("MediaKind::Audio"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Image, Gallery, Audio)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("GraphQL")
            || content.contains("TweetDetail")
            || content.contains("syndication"),
        "A especificação deve descrever o fluxo de resolução via GraphQL/Syndication"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("MP4") || content.contains("variants"),
        "A especificação deve cobrir formatos de vídeo e manifestos"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_facebook_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("facebook.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/facebook.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/facebook.md");

    // 1. Identidade
    assert!(
        content.contains("facebook"),
        "A especificação deve conter o ID 'facebook'"
    );
    assert!(
        content.contains("facebook.com")
            && content.contains("fb.watch")
            && content.contains("fb.com"),
        "A especificação deve listar os domínios oficiais do Facebook"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/watch")
            && content.contains("/reel")
            && content.contains("/photo")
            && content.contains("fb.watch")
            && content.contains("/posts/"),
        "A especificação deve cobrir watch, reels, fotos, links curtos e posts"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Image")
            && content.contains("MediaKind::Gallery")
            && content.contains("MediaKind::Live"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Image, Gallery, Live)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("GraphQL") || content.contains("SSR") || content.contains("oEmbed"),
        "A especificação deve descrever o fluxo de resolução via GraphQL/SSR/oEmbed"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("MP4") || content.contains("DASH"),
        "A especificação deve cobrir formatos de vídeo e manifestos"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_reddit_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("reddit.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/reddit.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/reddit.md");

    // 1. Identidade
    assert!(
        content.contains("reddit"),
        "A especificação deve conter o ID 'reddit'"
    );
    assert!(
        content.contains("reddit.com")
            && content.contains("redd.it")
            && content.contains("v.redd.it")
            && content.contains("i.redd.it"),
        "A especificação deve listar os domínios oficiais do Reddit"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/comments/")
            && content.contains("v.redd.it")
            && content.contains("i.redd.it")
            && content.contains("redd.it")
            && content.contains("/r/"),
        "A especificação deve cobrir posts, vídeos v.redd.it, fotos i.redd.it, redd.it e subreddits"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Image")
            && content.contains("MediaKind::Gallery")
            && content.contains("MediaKind::Channel"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Image, Gallery, Channel)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains(".json") || content.contains("API") || content.contains("Listing"),
        "A especificação deve descrever o fluxo de resolução via JSON API/Listing"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("DASH") || content.contains("MP4"),
        "A especificação deve cobrir formatos de vídeo e manifestos"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_pinterest_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("pinterest.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/pinterest.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/pinterest.md");

    // 1. Identidade
    assert!(
        content.contains("pinterest"),
        "A especificação deve conter o ID 'pinterest'"
    );
    assert!(
        content.contains("pinterest.com")
            && content.contains("pin.it")
            && content.contains("i.pinimg.com")
            && content.contains("v.pinimg.com"),
        "A especificação deve listar os domínios oficiais do Pinterest"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/pin/")
            && content.contains("pin.it")
            && content.contains("i.pinimg.com")
            && content.contains("v.pinimg.com"),
        "A especificação deve cobrir pins, links curtos pin.it e CDNs de imagem e vídeo"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Image")
            && content.contains("MediaKind::Gallery")
            && content.contains("MediaKind::Channel"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Image, Gallery, Channel)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("PinResource")
            || content.contains("BoardFeedResource")
            || content.contains("API"),
        "A especificação deve descrever o fluxo de resolução via API PinResource/BoardFeedResource"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("MP4") || content.contains("originals"),
        "A especificação deve cobrir formatos de vídeo e resoluções originais"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_twitch_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("twitch.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/twitch.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/twitch.md");

    // 1. Identidade
    assert!(
        content.contains("twitch"),
        "A especificação deve conter o ID 'twitch'"
    );
    assert!(
        content.contains("twitch.tv") && content.contains("clips.twitch.tv"),
        "A especificação deve listar os domínios oficiais do Twitch"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("/videos/")
            && content.contains("/clip/")
            && content.contains("clips.twitch.tv")
            && content.contains("/collections/"),
        "A especificação deve cobrir VODs, clips, canais e coleções"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Live")
            && content.contains("MediaKind::Playlist"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Live, Playlist)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("GraphQL") || content.contains("gql") || content.contains("Usher"),
        "A especificação deve descrever o fluxo de resolução via GraphQL/Usher"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") || content.contains("MP4") || content.contains("1080p60"),
        "A especificação deve cobrir formatos HLS e MP4 de clips"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_vimeo_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("vimeo.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/vimeo.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/vimeo.md");

    // 1. Identidade
    assert!(
        content.contains("vimeo"),
        "A especificação deve conter o ID 'vimeo'"
    );
    assert!(
        content.contains("vimeo.com") && content.contains("player.vimeo.com"),
        "A especificação deve listar os domínios oficiais do Vimeo"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("player.vimeo.com")
            && content.contains("/channels/")
            && content.contains("/showcase/")
            && content.contains("/event/"),
        "A especificação deve cobrir vídeos, unlisted, embeds, canais, showcases e eventos ao vivo"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Video")
            && content.contains("MediaKind::Live")
            && content.contains("MediaKind::Playlist"),
        "A especificação deve mapear os tipos para o domínio Savor (Video, Live, Playlist)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("player.vimeo.com")
            || content.contains("config")
            || content.contains("API"),
        "A especificação deve descrever o fluxo de resolução via player config/API"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") && content.contains("MP4") && content.contains("1080p"),
        "A especificação deve cobrir formatos HLS e MP4 progressivo"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_soundcloud_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("soundcloud.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/soundcloud.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/soundcloud.md");

    // 1. Identidade
    assert!(
        content.contains("soundcloud"),
        "A especificação deve conter o ID 'soundcloud'"
    );
    assert!(
        content.contains("soundcloud.com") && content.contains("on.soundcloud.com"),
        "A especificação deve listar os domínios oficiais do SoundCloud"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("sets/")
            && content.contains("s-")
            && content.contains("on.soundcloud.com"),
        "A especificação deve cobrir faixas, sets, tokens secretos e links curtos"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::Audio") && content.contains("MediaKind::Playlist"),
        "A especificação deve mapear os tipos para o domínio Savor (Audio, Playlist)"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape com cookies de sessão"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("api-v2.soundcloud.com")
            || content.contains("hydration")
            || content.contains("resolve"),
        "A especificação deve descrever o fluxo de resolução via API v2/Hydration"
    );
    assert!(
        content.contains("QuickJS") || content.contains("JsSandbox") || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("HLS") && content.contains("MP3") && content.contains("Opus"),
        "A especificação deve cobrir formatos MP3, HLS Opus e download original"
    );
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError")
            || content.contains("RateLimit")
            || content.contains("AuthenticationRequired"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_steam_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("steam.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/steam.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/steam.md");

    // 1. Identidade
    assert!(
        content.contains("steam"),
        "A especificação deve conter o ID 'steam'"
    );
    assert!(
        content.contains("steampowered.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_kwai_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("kwai.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/kwai.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/kwai.md");

    // 1. Identidade
    assert!(
        content.contains("kwai"),
        "A especificação deve conter o ID 'kwai'"
    );
    assert!(
        content.contains("kwai.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_flickr_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("flickr.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/flickr.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/flickr.md");

    // 1. Identidade
    assert!(
        content.contains("flickr"),
        "A especificação deve conter o ID 'flickr'"
    );
    assert!(
        content.contains("flickr.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_imgur_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("imgur.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/imgur.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/imgur.md");

    // 1. Identidade
    assert!(
        content.contains("imgur"),
        "A especificação deve conter o ID 'imgur'"
    );
    assert!(
        content.contains("imgur.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_giphy_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("giphy.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/giphy.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/giphy.md");

    // 1. Identidade
    assert!(
        content.contains("giphy"),
        "A especificação deve conter o ID 'giphy'"
    );
    assert!(
        content.contains("giphy.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_tumblr_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("tumblr.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/tumblr.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/tumblr.md");

    // 1. Identidade
    assert!(
        content.contains("tumblr"),
        "A especificação deve conter o ID 'tumblr'"
    );
    assert!(
        content.contains("tumblr.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_linkedin_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("linkedin.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/linkedin.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/linkedin.md");

    // 1. Identidade
    assert!(
        content.contains("linkedin"),
        "A especificação deve conter o ID 'linkedin'"
    );
    assert!(
        content.contains("linkedin.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_telegram_publico_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("telegram-publico.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/telegram-publico.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/telegram-publico.md");

    // 1. Identidade
    assert!(
        content.contains("telegram_publico"),
        "A especificação deve conter o ID 'telegram_publico'"
    );
    assert!(
        content.contains("t.me"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_discord_midia_publica_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("discord-midia-publica.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/discord-midia-publica.md deve existir"
    );

    let content = fs::read_to_string(&spec_path)
        .expect("Falha ao ler docs/extractors/discord-midia-publica.md");

    // 1. Identidade
    assert!(
        content.contains("discord_midia_publica"),
        "A especificação deve conter o ID 'discord_midia_publica'"
    );
    assert!(
        content.contains("discordapp.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_snapchat_stories_publicos_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("snapchat-stories-publicos.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/snapchat-stories-publicos.md deve existir"
    );

    let content = fs::read_to_string(&spec_path)
        .expect("Falha ao ler docs/extractors/snapchat-stories-publicos.md");

    // 1. Identidade
    assert!(
        content.contains("snapchat_stories_publicos"),
        "A especificação deve conter o ID 'snapchat_stories_publicos'"
    );
    assert!(
        content.contains("snapchat.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_vsco_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("vsco.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/vsco.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/vsco.md");

    // 1. Identidade
    assert!(
        content.contains("vsco"),
        "A especificação deve conter o ID 'vsco'"
    );
    assert!(
        content.contains("vsco.co"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_spotify_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("spotify.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/spotify.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/spotify.md");

    // 1. Identidade
    assert!(
        content.contains("spotify"),
        "A especificação deve conter o ID 'spotify'"
    );
    assert!(
        content.contains("spotify.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_apple_podcasts_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("apple-podcasts.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/apple-podcasts.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/apple-podcasts.md");

    // 1. Identidade
    assert!(
        content.contains("apple_podcasts"),
        "A especificação deve conter o ID 'apple_podcasts'"
    );
    assert!(
        content.contains("apple.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_deezer_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("deezer.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/deezer.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/deezer.md");

    // 1. Identidade
    assert!(
        content.contains("deezer"),
        "A especificação deve conter o ID 'deezer'"
    );
    assert!(
        content.contains("deezer.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_patreon_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("patreon.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/patreon.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/patreon.md");

    // 1. Identidade
    assert!(
        content.contains("patreon"),
        "A especificação deve conter o ID 'patreon'"
    );
    assert!(
        content.contains("patreon.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_ko_fi_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("ko-fi.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/ko-fi.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/ko-fi.md");

    // 1. Identidade
    assert!(
        content.contains("ko_fi"),
        "A especificação deve conter o ID 'ko_fi'"
    );
    assert!(
        content.contains("ko-fi.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_onlyfans_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("onlyfans.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/onlyfans.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/onlyfans.md");

    // 1. Identidade
    assert!(
        content.contains("onlyfans"),
        "A especificação deve conter o ID 'onlyfans'"
    );
    assert!(
        content.contains("onlyfans.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_fansly_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("fansly.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/fansly.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/fansly.md");

    // 1. Identidade
    assert!(
        content.contains("fansly"),
        "A especificação deve conter o ID 'fansly'"
    );
    assert!(
        content.contains("fansly.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_pornhub_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("pornhub.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/pornhub.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/pornhub.md");

    // 1. Identidade
    assert!(
        content.contains("pornhub"),
        "A especificação deve conter o ID 'pornhub'"
    );
    assert!(
        content.contains("pornhub.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_xvideos_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("xvideos.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/xvideos.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/xvideos.md");

    // 1. Identidade
    assert!(
        content.contains("xvideos"),
        "A especificação deve conter o ID 'xvideos'"
    );
    assert!(
        content.contains("xvideos.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_xhamster_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("xhamster.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/xhamster.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/xhamster.md");

    // 1. Identidade
    assert!(
        content.contains("xhamster"),
        "A especificação deve conter o ID 'xhamster'"
    );
    assert!(
        content.contains("xhamster.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_redtube_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("redtube.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/redtube.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/redtube.md");

    // 1. Identidade
    assert!(
        content.contains("redtube"),
        "A especificação deve conter o ID 'redtube'"
    );
    assert!(
        content.contains("redtube.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_youporn_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("youporn.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/youporn.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/youporn.md");

    // 1. Identidade
    assert!(
        content.contains("youporn"),
        "A especificação deve conter o ID 'youporn'"
    );
    assert!(
        content.contains("youporn.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_spankbang_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("spankbang.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/spankbang.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/spankbang.md");

    // 1. Identidade
    assert!(
        content.contains("spankbang"),
        "A especificação deve conter o ID 'spankbang'"
    );
    assert!(
        content.contains("spankbang.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_eporner_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root.join("docs").join("extractors").join("eporner.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/eporner.md deve existir"
    );

    let content = fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/eporner.md");

    // 1. Identidade
    assert!(
        content.contains("eporner"),
        "A especificação deve conter o ID 'eporner'"
    );
    assert!(
        content.contains("eporner.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_google_drive_publico_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("google-drive-publico.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/google-drive-publico.md deve existir"
    );

    let content = fs::read_to_string(&spec_path)
        .expect("Falha ao ler docs/extractors/google-drive-publico.md");

    // 1. Identidade
    assert!(
        content.contains("google_drive_publico"),
        "A especificação deve conter o ID 'google_drive_publico'"
    );
    assert!(
        content.contains("drive.google.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_dropbox_publico_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("dropbox-publico.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/dropbox-publico.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/dropbox-publico.md");

    // 1. Identidade
    assert!(
        content.contains("dropbox_publico"),
        "A especificação deve conter o ID 'dropbox_publico'"
    );
    assert!(
        content.contains("dropbox.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}

#[test]
fn test_onedrive_publico_extractor_spec_exists_and_conforms_to_template() {
    let root = get_workspace_root();
    let spec_path = root
        .join("docs")
        .join("extractors")
        .join("onedrive-publico.md");

    assert!(
        spec_path.exists(),
        "O arquivo docs/extractors/onedrive-publico.md deve existir"
    );

    let content =
        fs::read_to_string(&spec_path).expect("Falha ao ler docs/extractors/onedrive-publico.md");

    // 1. Identidade
    assert!(
        content.contains("onedrive_publico"),
        "A especificação deve conter o ID 'onedrive_publico'"
    );
    assert!(
        content.contains("onedrive.live.com"),
        "A especificação deve listar os domínios oficiais"
    );

    // 2. URLs suportadas
    assert!(
        content.contains("URLs Suportadas") || content.contains("Padrão"),
        "A especificação deve cobrir tabela de URLs suportadas"
    );

    // 3. Tipos de recurso
    assert!(
        content.contains("MediaKind::"),
        "A especificação deve mapear os tipos para o domínio Savor"
    );

    // 4. Autenticação
    assert!(
        content.contains("AnonymousAuth") && content.contains("Netscape"),
        "A especificação deve cobrir os modos anônimo e Netscape"
    );

    // 5. Fluxo de resolução e sandbox
    assert!(
        content.contains("QuickJS")
            || content.contains("JsSandbox")
            || content.contains("Sandbox")
            || content.contains("sandbox"),
        "A especificação deve documentar a execução do JS sandbox"
    );

    // 6. Formatos e DRM
    assert!(
        content.contains("DRM"),
        "A especificação deve conter a política explícita de DRM sem contorno"
    );

    // 7. Identidade canônica
    assert!(
        content.contains("CanonicalUrl") || content.contains("Canonical"),
        "A especificação deve definir regras de URL canônica"
    );

    // 8. Erros conhecidos
    assert!(
        content.contains("ExtractError"),
        "A especificação deve mapear erros conhecidos"
    );

    // 9. Fixtures e testes
    assert!(
        content.contains("fixtures/") || content.contains("Fixtures"),
        "A especificação deve planejar fixtures e golden tests"
    );

    // 10. Critérios de aceite
    assert!(
        content.contains("Critérios de Aceite") || content.contains("Aceite"),
        "A especificação deve listar critérios de aceite objetivos"
    );
}
