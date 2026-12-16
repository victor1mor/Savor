use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn test_cli_formats_invalid_url() {
    let mut cmd = Command::cargo_bin("savor-cli").unwrap();
    cmd.arg("formats")
        .arg("not_a_valid_url")
        .assert()
        .failure()
        .code(3); // UNSUPPORTED_URL
}

#[test]
fn test_cli_formats_json() {
    let mut cmd = Command::cargo_bin("savor-cli").unwrap();
    cmd.arg("formats")
        .arg("not_a_valid_url")
        .arg("--json")
        .assert()
        .failure()
        .code(3);
    // Wait, exit_with_error usa eprintln, então vai ter string de erro.
}

#[test]
fn test_cli_doctor_json() {
    let mut cmd = Command::cargo_bin("savor-cli").unwrap();
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""));
}

#[test]
fn test_cli_completion_bash() {
    let mut cmd = Command::cargo_bin("savor-cli").unwrap();
    cmd.arg("completion")
        .arg("bash")
        .assert()
        .success()
        .stdout(predicate::str::contains("complete -F"));
}
#[test]
fn real_download_and_readonly_dry_run() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("jobs.db");
    let output = temp.path().join("output");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let body = b"CLI real transport";
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        assert!(socket.read(&mut request).unwrap() > 0);
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        socket.write_all(body).unwrap();
    });
    let url = format!("http://{address}/media.bin");
    let mut dry = Command::cargo_bin("savor-cli").unwrap();
    dry.env("SAVOR_STORAGE_URL", &db)
        .args(["download", &url, "--dry-run", "--json"])
        .assert()
        .success();
    assert!(!db.exists());
    let result = Command::cargo_bin("savor-cli")
        .unwrap()
        .env("SAVOR_STORAGE_URL", &db)
        .env("SAVOR_NETWORK_SSRF_ALLOW_PRIVATE_IPS", "true")
        .args(["download", &url, "--output"])
        .arg(&output)
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: serde_json::Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(json["state"], "completed");
    assert_eq!(
        std::fs::read(json["checkpoint"]["data"]["file"].as_str().unwrap()).unwrap(),
        body
    );
    assert!(db.exists());
    server.join().unwrap();
}

#[test]
fn invalid_download_is_not_success() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["download", "not-a-url"])
        .assert()
        .failure();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "test", "https://example.com"])
        .assert()
        .failure();
}

#[test]
fn test_cli_exit_code_4_auth_required_instagram_and_cookies() {
    // Story exige login -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["inspect", "https://www.instagram.com/stories/instagram/"])
        .assert()
        .failure()
        .code(4);

    // Perfil exige login -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["download", "https://www.instagram.com/instagram/"])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.instagram.com/p/mf0PAYtPrg/",
            "--cookies",
            "caminho_inexistente_cookies_s0161.txt",
        ])
        .assert()
        .failure()
        .code(4);
}

#[test]
fn test_cli_exit_code_6_network_and_rate_limit() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("jobs.db");
    let output = temp.path().join("output");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut req = [0; 4096];
        let _ = socket.read(&mut req);
        write!(
            socket,
            "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 16\r\nConnection: close\r\n\r\nTooManyRequests!"
        )
        .unwrap();
    });
    let url = format!("http://{address}/media.bin");
    Command::cargo_bin("savor-cli")
        .unwrap()
        .env("SAVOR_STORAGE_URL", &db)
        .env("SAVOR_NETWORK_SSRF_ALLOW_PRIVATE_IPS", "true")
        // O servidor responde uma vez so: sem repeticao, o 429 vira codigo 6 na hora.
        .env("SAVOR_DOWNLOAD_RETRIES", "0")
        .args(["download", &url, "--output"])
        .arg(&output)
        .assert()
        .failure()
        .code(6); // NETWORK_FAILURE
    server.join().unwrap();
}

/// Com a configuracao padrao (download.retries = 8), um 503 seguido de 200 baixa o arquivo.
#[test]
fn test_cli_download_retries_503_then_succeeds() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("jobs.db");
    let output = temp.path().join("output");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let replies = [
            "HTTP/1.1 503 Service Unavailable
Content-Length: 4
Connection: close

busy"
                .to_string(),
            "HTTP/1.1 200 OK
Content-Type: application/octet-stream
Content-Length: 10
Connection: close

0123456789"
                .to_string(),
        ];
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            let mut req = [0; 4096];
            let _ = socket.read(&mut req);
            socket.write_all(reply.as_bytes()).unwrap();
        }
    });
    let url = format!("http://{address}/media.bin");
    Command::cargo_bin("savor-cli")
        .unwrap()
        .env("SAVOR_STORAGE_URL", &db)
        .env("SAVOR_NETWORK_SSRF_ALLOW_PRIVATE_IPS", "true")
        .args(["download", &url, "--output"])
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("completed"));
    server.join().unwrap();
    let files: Vec<_> = std::fs::read_dir(&output)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .collect();
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(files[0].path()).unwrap(), b"0123456789");
}

#[test]
fn test_cli_extractor_health_and_list_include_instagram() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"instagram\""))
        .stdout(predicate::str::contains("\"stable\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored instagram",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"instagram\""));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "instagram"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"instagram\""))
        .stdout(predicate::str::contains("\"stable\""));
}

#[test]
fn test_cli_tiktok_unsupported_routes_fail_closed() {
    for url in [
        "https://www.tiktok.com/@tiktok",
        "https://www.tiktok.com/music/original-sound-7289123456789012345",
        "https://www.tiktok.com/tag/rustlang",
        "https://www.tiktok.com/@tiktok/collection/test-7371330159376370462",
        "https://www.tiktok.com/@tiktok/live",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_extractor_health_and_list_include_tiktok() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"tiktok\""))
        .stdout(predicate::str::contains("\"stable\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored tiktok",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"tiktok\""));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "tiktok"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"tiktok\""))
        .stdout(predicate::str::contains("\"stable\""));
}

#[test]
fn test_cli_extractor_list_includes_x_twitter() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"x-twitter\""));
}

#[test]
fn test_cli_exit_code_4_missing_cookies_file_tiktok() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.tiktok.com/@tiktok/video/7106594312292453675",
            "--cookies",
            "caminho_inexistente_cookies_tiktok_s0165.txt",
        ])
        .assert()
        .failure()
        .code(4);
}

#[test]
fn test_cli_x_twitter_unsupported_routes_fail_closed() {
    for url in [
        "https://x.com/NASA",
        "https://x.com/i/broadcasts/1mrxmyVbwPjGy",
        "https://x.com/i/spaces/1eaJbNqWkgoxX",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_exit_code_4_cookies_file_x_twitter() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://x.com/historyinmemes/status/1790637656616943991",
            "--cookies",
            "caminho_inexistente_cookies_x_twitter_s0169.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies ilegível / malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_x_cookies.txt");
    let secret = "SUPER_SECRET_X_COOKIE_S0169_999";
    std::fs::write(
        &bad_cookies,
        format!(".x.com\tTRUE\t/\tmalformed_col\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://x.com/historyinmemes/status/1790637656616943991",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_health_and_show_include_x_twitter() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"x-twitter\""))
        .stdout(predicate::str::contains("\"stable\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored x_twitter",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "x-twitter"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"x-twitter\""))
        .stdout(predicate::str::contains("\"stable\""))
        .stdout(predicate::str::contains("\"canary_url\""));
}

#[test]
fn test_cli_extractor_list_includes_facebook() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"facebook\""));
}

#[test]
fn test_cli_facebook_unsupported_routes_fail_closed() {
    for url in [
        "https://www.facebook.com/meta",
        "https://www.facebook.com/groups/rustlang",
        "https://www.facebook.com/events/1234567890",
        "https://www.facebook.com/watchparty/987654321",
        "https://www.facebook.com/ads/library/?id=555666",
        "https://www.facebook.com/watch/live/?v=10158888999911122",
        "https://www.facebook.com/photo.php?fbid=987654321098765",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_extractor_list_includes_reddit() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"reddit\""));
}

#[test]
fn test_cli_reddit_unsupported_routes_fail_closed() {
    for url in [
        "https://www.reddit.com/r/rust/",
        "https://www.reddit.com/user/spez/",
        "https://www.reddit.com/r/pics/s/AbCdEf123",
        "https://v.redd.it/zv89llsvexdz",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_extractor_list_includes_vimeo() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"vimeo\""));
}

#[test]
fn test_cli_vimeo_unsupported_routes_fail_closed() {
    for url in [
        "https://vimeo.com/channels/staffpicks",
        "https://vimeo.com/showcase/3253534",
        "https://vimeo.com/groups/travelhd",
        "https://vimeo.com/event/123456",
        "https://vimeo.com/user15094485",
        "https://vimeo.com/ondemand/filme",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_extractor_list_includes_pinterest() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"pinterest\""));
}

#[test]
fn test_cli_pinterest_unsupported_routes_fail_closed() {
    for url in [
        "https://www.pinterest.com/nasa/space/",
        "https://www.pinterest.com/nasa/",
        "https://www.pinterest.com/nasa/_created/",
        "https://v1.pinimg.com/videos/mc/hls/12/83/f0/x.m3u8",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_pinterest() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"pinterest\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored pinterest",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "pinterest"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"pinterest\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://www.pinterest.com/pin/463237511682560904/",
        ));
}

#[test]
fn test_cli_exit_code_4_cookies_file_pinterest() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.pinterest.com/pin/463237511682560904/",
            "--cookies",
            "caminho_inexistente_cookies_pinterest_s0181.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_pinterest_cookies.txt");
    let secret = "SUPER_SECRET_PINTEREST_COOKIE_S0181_999";
    std::fs::write(
        &bad_cookies,
        format!(".pinterest.com\tTRUE\t/\tmalformed_col\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.pinterest.com/pin/463237511682560904/",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_steam() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"steam\""));
}

#[test]
fn test_cli_steam_unsupported_routes_fail_closed() {
    for url in [
        "https://steamcommunity.com/broadcast/watch/76561199073851486",
        "https://steamcommunity.com/sharedfiles/filedetails/?id=2717708756",
        "https://store.steampowered.com/sub/54029/",
        "https://store.steampowered.com/bundle/232/",
        "https://steamcommunity.com/id/gabelogannewell",
        "https://steamcommunity.com/app/105600/videos/",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_steam() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"steam\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored steam",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "steam"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"steam\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://store.steampowered.com/app/1817070/",
        ))
        .stdout(predicate::str::contains("steamcommunity.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_steam() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://store.steampowered.com/app/1817070/",
            "--cookies",
            "caminho_inexistente_cookies_steam_s0246.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_steam_cookies.txt");
    let secret = "SUPER_SECRET_STEAM_COOKIE_S0246_999";
    std::fs::write(
        &bad_cookies,
        format!(
            "store.steampowered.com	FALSE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://store.steampowered.com/app/1817070/",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_kwai() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"kwai\""));
}

#[test]
fn test_cli_kwai_unsupported_routes_fail_closed() {
    for url in [
        "https://www.kwai.com/@_minevlog_",
        "https://www.kwai.com/@_minevlog_/live",
        "https://www.kwai.com/live/123",
        "https://www.kuaishou.com/short-video/3x123",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_kwai() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"kwai\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored kwai",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "kwai"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"kwai\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://www.kwai.com/@_minevlog_/video/5257539725394987314",
        ));
}

#[test]
fn test_cli_exit_code_4_cookies_file_kwai() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.kwai.com/@_minevlog_/video/5257539725394987314",
            "--cookies",
            "caminho_inexistente_cookies_kwai_s0261.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_kwai_cookies.txt");
    let secret = "SUPER_SECRET_KWAI_COOKIE_S0261_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".kwai.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.kwai.com/@_minevlog_/video/5257539725394987314",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_imgur() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"imgur\""));
}

#[test]
fn test_cli_imgur_unsupported_routes_fail_closed() {
    for url in [
        "https://imgur.com/user/imgur",
        "https://imgur.com/user/imgur/posts",
        "https://imgur.com/t/funny",
        "https://imgur.com/r/aww",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_imgur() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"imgur\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored imgur",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "imgur"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"imgur\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("https://imgur.com/A61SaA1"))
        .stdout(predicate::str::contains("i.imgur.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_imgur() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://imgur.com/A61SaA1",
            "--cookies",
            "caminho_inexistente_cookies_imgur_s0294.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_imgur_cookies.txt");
    let secret = "SUPER_SECRET_IMGUR_COOKIE_S0294_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".imgur.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://imgur.com/A61SaA1",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stdout(predicate::str::contains(secret).not())
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_giphy() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"giphy\""));
}

#[test]
fn test_cli_giphy_unsupported_routes_fail_closed() {
    for url in [
        "https://giphy.com/tvlandclassic",
        "https://giphy.com/channel/tvlandclassic",
        "https://giphy.com/search/cat",
        "https://giphy.com/explore/cat",
        "https://giphy.com/stickers",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_giphy() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"giphy\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored giphy",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "giphy"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"giphy\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm",
        ))
        .stdout(predicate::str::contains("gph.is"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_giphy() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://giphy.com/gifs/zIopIEcaYlfRm",
            "--cookies",
            "caminho_inexistente_cookies_giphy_s0318.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_giphy_cookies.txt");
    let secret = "SUPER_SECRET_GIPHY_COOKIE_S0318_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".giphy.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://giphy.com/gifs/zIopIEcaYlfRm",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stdout(predicate::str::contains(secret).not())
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_tumblr() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"tumblr\""));
}

#[test]
fn test_cli_tumblr_unsupported_routes_fail_closed() {
    for url in [
        "https://www.tumblr.com/nasa",
        "https://www.tumblr.com/tagged/space",
        "https://www.tumblr.com/search/space",
        "https://www.tumblr.com/dashboard",
        "https://nasa.tumblr.com/",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_tumblr() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"tumblr\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored tumblr",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "tumblr"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"tumblr\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://www.tumblr.com/maskofthedragon/626907179849564160",
        ))
        .stdout(predicate::str::contains("www.tumblr.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_tumblr() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.tumblr.com/maskofthedragon/626907179849564160",
            "--cookies",
            "caminho_inexistente_cookies_tumblr_s0324.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_tumblr_cookies.txt");
    let secret = "SUPER_SECRET_TUMBLR_COOKIE_S0324_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".tumblr.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.tumblr.com/maskofthedragon/626907179849564160",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stdout(predicate::str::contains(secret).not())
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_dropbox_publico() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"dropbox_publico\""));
}

#[test]
fn test_cli_dropbox_unsupported_routes_fail_closed() {
    for url in [
        "https://www.dropbox.com/scl/fo/zjfqse5txqfd7twa8iewj/AOfZzSYWUSKle2HD7XF7kzQ?rlkey=6tg3jkp4tv6a5vt58a6dag0mm&dl=0",
        "https://www.dropbox.com/sh/2mgpiuq7kv8nqdf/AABy-fW4dkydT4GmWi2mdOUDa?dl=0",
        "https://uc27b85db5caebee34ffe08b3d39.dl.dropboxusercontent.com/cd/0/get/TOKEN/file?dl=1",
        "https://www.dropbox.com/home",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_dropbox_publico() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"dropbox_publico\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored dropbox",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "dropbox_publico"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"dropbox_publico\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/",
        ))
        .stdout(predicate::str::contains("www.dropbox.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_dropbox() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.dropbox.com/s/nelirfsxnmcfbfh",
            "--cookies",
            "caminho_inexistente_cookies_dropbox_s0465.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_dropbox_cookies.txt");
    let secret = "SUPER_SECRET_DROPBOX_COOKIE_S0465_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".dropbox.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.dropbox.com/s/nelirfsxnmcfbfh",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stdout(predicate::str::contains(secret).not())
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn live_duration_rejects_zero_before_resolving_the_url() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["download", "invalid", "--live-duration", "0"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--live-duration"));
}

#[test]
fn bluesky_direct_links_hide_the_account_in_displayed_metadata() {
    for ext in ["mp4", "m3u8", "mpd"] {
        let url = format!("https://video.bsky.app/watch/example.invalid/sample.{ext}");
        for command in [&["download", "--dry-run"][..], &["inspect"]] {
            Command::cargo_bin("savor-cli")
                .unwrap()
                .args(command)
                .arg(&url)
                .arg("--json")
                .assert()
                .success()
                .stdout(predicate::str::contains("example").not());
        }
    }
}

#[test]
fn bluesky_cli_identifies_site_and_rejects_non_post_links() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "bluesky"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("bsky.app"));
    for path in ["feed/example.mp4", "lists/example.m3u8", "live/example.mpd"] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .arg("inspect")
            .arg(format!("https://bsky.app/profile/example.invalid/{path}"))
            .assert()
            .code(2);
    }
}

#[test]
fn odysee_cli_rejects_unsupported_routes_and_hides_media_paths() {
    let health: serde_json::Value =
        serde_json::from_str(include_str!("../../../docs/extractors/health.json")).unwrap();
    let entry = health["extractors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "odysee")
        .unwrap();
    let canary = entry["canary_urls"][0].as_str().unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "odysee"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(format!(
            "\"canary_url\":\"{canary}\""
        )));
    for path in ["@example:1", "$/list/queue", "$/list/example.mp4"] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .arg("inspect")
            .arg(format!("https://odysee.com/{path}"))
            .assert()
            .code(2);
    }
    for url in [
        "https://cloud.odysee.live/example/master.m3u8",
        "https://player.odycdn.com/example/video.mp4",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url, "--json"])
            .assert()
            .success()
            .stdout(predicate::str::contains("example").not());
    }
}

#[test]
fn dailymotion_cli_identifies_site_and_rejects_non_video_links() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "dailymotion"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("dailymotion.com"));
    for url in [
        "https://www.dailymotion.com/playlist/example",
        "https://www.dailymotion.com/channel/example.mp4",
        "https://dai.ly/other/example.m3u8",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .code(2);
    }
}

#[test]
fn onedrive_cli_rejects_unsupported_routes_before_generic_extractors() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "onedrive_publico"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""));
    for command in [&["inspect"][..], &["formats"], &["extractor", "test"]] {
        for path in ["w/c/amostra", "f/c/amostra.mp4", "f/c/amostra.m3u8"] {
            Command::cargo_bin("savor-cli")
                .unwrap()
                .args(command)
                .arg(format!("https://1drv.ms/{path}"))
                .assert()
                .code(2)
                .stderr(predicate::str::contains("amostra").not());
        }
    }
}

#[test]
fn vsco_cli_publishes_the_extractor_and_rejects_non_post_routes() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "vsco"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("\"vsco.co\""));

    for url in [
        "https://vsco.co/",
        "https://vsco.co/sample/gallery",
        "https://vsco.co/sample/media/invalid.jpg",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2);
    }
}

#[test]
fn test_cli_extractor_list_includes_google_drive_publico() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"google_drive_publico\""));
}

#[test]
fn test_cli_google_drive_unsupported_routes_fail_closed() {
    // Pasta, Docs, Planilhas, Apresentações e rota desconhecida: código 2, sem rede.
    for url in [
        "https://drive.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI",
        "https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/spreadsheets/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/presentation/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://drive.google.com/drive/my-drive",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_google_drive_publico() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"google_drive_publico\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored google_drive",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "google_drive_publico"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"google_drive_publico\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view",
        ))
        .stdout(predicate::str::contains("drive.usercontent.google.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_google_drive() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view",
            "--cookies",
            "caminho_inexistente_cookies_google_drive_s0462.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_google_cookies.txt");
    let secret = "SUPER_SECRET_GOOGLE_COOKIE_S0462_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".google.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stdout(predicate::str::contains(secret).not())
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_telegram_publico() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"telegram_publico\""));
}

#[test]
fn test_cli_telegram_refused_routes_fail_closed() {
    for url in [
        "https://t.me/durov",
        "https://t.me/s/durov",
        "https://t.me/+AbCdEfGh123",
        "https://t.me/joinchat/AbCdEfGh123",
        "https://t.me/addstickers/Animals",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
    // Canal privado: só com conta, que o Savor não usa -> AUTH_REQUIRED (4), sem rede.
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["inspect", "https://t.me/c/1006503122/562"])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains("privado"));
}

#[test]
fn test_cli_extractor_health_and_show_include_telegram_publico() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"telegram_publico\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored telegram_publico",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "telegram_publico"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"telegram_publico\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("https://t.me/europa_press/613"))
        .stdout(predicate::str::contains("telegram.me"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_telegram() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://t.me/europa_press/613",
            "--cookies",
            "caminho_inexistente_cookies_telegram_s0363.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_telegram_cookies.txt");
    let secret = "SUPER_SECRET_TELEGRAM_COOKIE_S0363_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".t.me	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://t.me/europa_press/613",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stdout(predicate::str::contains(secret).not())
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_show_uses_published_health_state() {
    // Facebook e YouTube publicados como stable com canary_url em health.json.
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "facebook"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"facebook\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("\"canary_url\""));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "youtube"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""));
}

#[test]
fn test_cli_extractor_health_and_show_include_facebook() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"facebook\""))
        .stdout(predicate::str::contains("\"stable\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored facebook",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "facebook"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"facebook\""))
        .stdout(predicate::str::contains("\"stable\""))
        .stdout(predicate::str::contains("\"canary_url\""));
}

#[test]
fn test_cli_extractor_health_and_show_include_reddit() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"reddit\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored reddit",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "reddit"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"reddit\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("\"canary_url\""));
}

#[test]
fn test_cli_extractor_health_and_show_include_vimeo() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"vimeo\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored vimeo",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "vimeo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"vimeo\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains("https://vimeo.com/1236237071"))
        .stdout(predicate::str::contains("player.vimeo.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_vimeo() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://vimeo.com/1236237071",
            "--cookies",
            "caminho_inexistente_cookies_vimeo_s0189.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_vimeo_cookies.txt");
    let secret = "SUPER_SECRET_VIMEO_COOKIE_S0189_999";
    std::fs::write(
        &bad_cookies,
        format!(".vimeo.com\tTRUE\t/\tmalformed_col\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://vimeo.com/1236237071",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_exit_code_4_cookies_file_reddit() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.reddit.com/r/Unexpected/comments/1cl9h0u/",
            "--cookies",
            "caminho_inexistente_cookies_reddit_s0177.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_reddit_cookies.txt");
    let secret = "SUPER_SECRET_REDDIT_COOKIE_S0177_999";
    std::fs::write(
        &bad_cookies,
        format!(".reddit.com\tTRUE\t/\tmalformed_col\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.reddit.com/r/Unexpected/comments/1cl9h0u/",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_exit_code_4_cookies_file_facebook() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.facebook.com/cnn/videos/10155529876156509/",
            "--cookies",
            "caminho_inexistente_cookies_facebook_s0173.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_fb_cookies.txt");
    let secret = "SUPER_SECRET_FB_COOKIE_S0173_999";
    std::fs::write(
        &bad_cookies,
        format!(".facebook.com\tTRUE\t/\tmalformed_col\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.facebook.com/cnn/videos/10155529876156509/",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_twitch() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"twitch\""));
}

#[test]
fn test_cli_twitch_unsupported_routes_fail_closed() {
    for url in [
        "https://www.twitch.tv/riotgames/videos",
        "https://www.twitch.tv/collections/o9zZer3IQBhTJw",
        "https://www.twitch.tv/riotgames/about",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_twitch() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"twitch\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored twitch",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "twitch"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"twitch\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "\"canary_url\":\"https://www.twitch.tv/videos/5938473\"",
        ));
}

#[test]
fn test_cli_exit_code_4_cookies_file_twitch() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4), antes de acessar a rede.
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.twitch.tv/videos/5938473",
            "--cookies",
            "caminho_inexistente_cookies_twitch_s0185.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_twitch_cookies.txt");
    let secret = "SUPER_SECRET_TWITCH_AUTH_TOKEN_S0185_999";
    std::fs::write(
        &bad_cookies,
        format!(".twitch.tv\tTRUE\t/\tmalformed_col\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.twitch.tv/videos/5938473",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_soundcloud() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"soundcloud\""));
}

#[test]
fn test_cli_soundcloud_unsupported_routes_fail_closed() {
    // Recusadas antes de qualquer pedido de rede.
    for url in [
        "https://soundcloud.com/giovannisarani",
        "https://soundcloud.com/giovannisarani/likes",
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep/s-AbC12",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportado"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_soundcloud() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"soundcloud\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored soundcloud",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "soundcloud"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"soundcloud\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://soundcloud.com/giovannisarani/mezzo-valzer",
        ))
        .stdout(predicate::str::contains("on.soundcloud.com"));
}

#[test]
fn test_cli_exit_code_4_cookies_file_soundcloud() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://soundcloud.com/giovannisarani/mezzo-valzer",
            "--cookies",
            "caminho_inexistente_cookies_soundcloud_s0193.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_soundcloud_cookies.txt");
    let secret = "SUPER_SECRET_SOUNDCLOUD_OAUTH_S0193_999";
    std::fs::write(
        &bad_cookies,
        format!(".soundcloud.com\tTRUE\t/\tmalformed_col\toauth_token\t{secret}\n"),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://soundcloud.com/giovannisarani/mezzo-valzer",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
fn test_cli_extractor_list_includes_flickr() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"flickr\""));
}

#[test]
fn test_cli_flickr_unsupported_routes_fail_closed() {
    for url in [
        "https://www.flickr.com/photos/andreasfery/albums/72157700000000000",
        "https://flic.kr/s/aHsmP3x5Ux",
        "https://www.flickr.com/photos/andreasfery/galleries/72157700000000000/",
        "https://www.flickr.com/photos/andreasfery/",
        "https://www.flickr.com/groups/flickrfriday/",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2)
            .stderr(predicate::str::contains("ainda não suportad"));
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_flickr() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"flickr\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored flickr",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "flickr"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"flickr\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(
            "https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/",
        ));
}

#[test]
fn test_cli_exit_code_4_cookies_file_flickr() {
    // Arquivo de cookies inexistente -> AUTH_REQUIRED (4)
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/",
            "--cookies",
            "caminho_inexistente_cookies_flickr_s0291.txt",
        ])
        .assert()
        .failure()
        .code(4);

    // Arquivo de cookies malformado -> AUTH_REQUIRED (4) sem vazar segredo
    let temp = tempfile::tempdir().unwrap();
    let bad_cookies = temp.path().join("malformed_flickr_cookies.txt");
    let secret = "SUPER_SECRET_FLICKR_COOKIE_S0291_999";
    std::fs::write(
        &bad_cookies,
        format!(
            ".flickr.com	TRUE	/	malformed_col	{secret}
"
        ),
    )
    .unwrap();
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args([
            "download",
            "https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/",
            "--cookies",
            bad_cookies.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains(secret).not());
}

#[test]
#[ignore = "usa uma faixa pública do Spotify como canary de recusa"]
fn spotify_live_recusa_drm() {
    Command::cargo_bin("savor-cli")
        .expect("binário do Savor")
        .args([
            "inspect",
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
        ])
        .assert()
        .code(5)
        .stderr(predicate::str::contains("O player do Spotify usa DRM"));
}

#[test]
#[ignore = "usa uma faixa e redirecionamentos públicos do Deezer"]
fn deezer_live_recusa_drm() {
    for url in [
        "https://www.deezer.com/en/track/3135556",
        "https://link.deezer.com/s/34zCi0S9epZZBaagDVgee",
        "https://deezer.page.link/mQ3iea4WLFcELC6EA",
    ] {
        Command::cargo_bin("savor-cli")
            .expect("binário do Savor")
            .args(["inspect", url])
            .assert()
            .code(5)
            .stderr(predicate::str::contains(
                "O Deezer protege o catálogo com DRM",
            ));
    }
}

const APPLE_PODCASTS_PUBLIC: &str =
    "https://podcasts.apple.com/us/podcast/lawyer-up/id394775318?i=1000803664923";

#[test]
fn test_cli_apple_podcasts_health_and_show() {
    let health = Command::cargo_bin("savor-cli")
        .expect("CLI")
        .args(["extractor", "health", "--json"])
        .assert()
        .success();
    let parsed: serde_json::Value =
        serde_json::from_slice(&health.get_output().stdout).expect("JSON");
    let entry = parsed["extractors"]
        .as_array()
        .expect("extratores")
        .iter()
        .find(|entry| entry["id"] == "apple_podcasts")
        .expect("Apple Podcasts publicado");
    assert_eq!(entry["state"], "stable");
    assert_eq!(entry["canary_urls"][0], APPLE_PODCASTS_PUBLIC);

    Command::cargo_bin("savor-cli")
        .expect("CLI")
        .args(["extractor", "show", "apple_podcasts"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(APPLE_PODCASTS_PUBLIC));
}

#[test]
fn test_cli_apple_podcasts_cookies_invalidos_sem_expor_valor() {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let missing = dir.path().join("missing.txt");
    let malformed = dir.path().join("malformed.txt");
    let fake = "INVENTADO-APPLE-MALFORMADO";
    std::fs::write(
        &malformed,
        format!("podcasts.apple.com\tFALSE\t/\tINVALIDO\t0\tsession\t{fake}\n"),
    )
    .expect("cookie malformado");
    for file in [missing, malformed] {
        Command::cargo_bin("savor-cli")
            .expect("CLI")
            .args(["download", APPLE_PODCASTS_PUBLIC, "--cookies"])
            .arg(file)
            .assert()
            .code(4)
            .stderr(predicate::str::contains(fake).not());
    }
}

fn apple_podcasts_download(
    dir: &tempfile::TempDir,
    cookies: Option<&std::path::Path>,
    dry_run: bool,
) -> assert_cmd::assert::Assert {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin("savor-cli"));
    cmd.env("SAVOR_STORAGE_URL", dir.path().join("queue.db"))
        .args(["download", APPLE_PODCASTS_PUBLIC, "--json", "--output"])
        .arg(dir.path().join("out"));
    if let Some(path) = cookies {
        cmd.arg("--cookies").arg(path);
    }
    if dry_run {
        cmd.arg("--dry-run");
    }
    cmd.assert().success()
}

#[test]
#[ignore = "baixa o enclosure real de um episódio público"]
fn apple_podcasts_live_download() {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let result = apple_podcasts_download(&dir, None, false);
    let job: serde_json::Value =
        serde_json::from_slice(&result.get_output().stdout).expect("JSON da CLI");
    assert_eq!(job["state"], "completed");
    let path = std::path::Path::new(job["checkpoint"]["data"]["file"].as_str().expect("arquivo"));
    assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("mp3"));
    let bytes = std::fs::read(path).expect("arquivo de áudio");
    // Medido em 02/12/2026: 48.819.738 bytes, SHA-256 igual ao do enclosure baixado com curl.
    // O editor pode trocar a propaganda inserida; por isso o piso é 10 MB e não o valor exato.
    assert!(
        bytes.len() > 10_000_000,
        "áudio curto demais: {} bytes",
        bytes.len()
    );
    assert_eq!(
        job["checkpoint"]["data"]["blake3"].as_str(),
        Some(blake3::hash(&bytes).to_hex().as_str()),
        "o blake3 informado pela CLI precisa ser o do arquivo gravado"
    );
}

#[test]
#[ignore = "baixa episódio público com cookies inventados"]
fn apple_podcasts_live_fake_cookies() {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let file = dir.path().join("cookies.txt");
    let fake = "INVENTADO-APPLE-S0393";
    let external = "INVENTADO-CDN-S0393";
    std::fs::write(&file, format!("# Netscape HTTP Cookie File\npodcasts.apple.com\tFALSE\t/\tTRUE\t0\tsavor_fake_session\t{fake}\nmgln.ai\tFALSE\t/\tTRUE\t0\tsavor_fake_publisher\t{external}\n"))
        .expect("cookies inventados");

    for dry_run in [true, false] {
        let result = apple_podcasts_download(&dir, Some(&file), dry_run);
        let output = result.get_output();
        let job: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON da CLI");
        if dry_run {
            assert_eq!(job["dry_run"], true);
        } else {
            assert_eq!(job["state"], "completed");
        }
        for bytes in [&output.stdout, &output.stderr] {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains(fake) && !text.contains(external));
        }
    }

    for name in ["queue.db", "queue.db-wal", "queue.db-shm"] {
        let path = dir.path().join(name);
        if name == "queue.db" || path.exists() {
            let bytes = std::fs::read(path).expect("ler SQLite");
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(fake) && !text.contains(external));
        }
    }
}

#[test]
#[ignore = "consulta episódio exclusivo de assinantes e episódio inexistente no Apple Podcasts"]
fn apple_podcasts_live_recusas() {
    for (url, code, message) in [
        ("https://podcasts.apple.com/us/podcast/subscriber-bonus-q-a-with-whit-johnson/id987967575?i=1000789049943", 4, "exclusivo para assinantes"),
        ("https://podcasts.apple.com/us/podcast/99-invisible/id394775318?i=1000000000000", 6, "Episódio não encontrado"),
        ("https://podcasts.apple.com/us/podcast/99-invisible/id394775318", 2, "Programa inteiro ainda não suportado"),
        ("https://music.apple.com/us/album/1989/1440935467", 5, "O Apple Music protege"),
    ] {
        Command::cargo_bin("savor-cli").expect("CLI")
            .args(["inspect", url])
            .assert().code(code)
            .stderr(predicate::str::contains(message));
    }
}

// Discord-midia-publica (S0366): recusas sem rede e health publicado.

const DISCORD_EMOJI_CANARY: &str = "https://cdn.discordapp.com/emojis/1000632669622767686.gif";

#[test]
fn test_cli_extractor_list_includes_discord_midia_publica() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"discord_midia_publica\""));
}

/// Anexo sem assinatura e com assinatura vencida: código 4 antes de qualquer pedido, sem repetir
/// a assinatura na saída.
#[test]
fn test_cli_discord_attachment_without_valid_signature_is_code_4() {
    let attachment =
        "https://cdn.discordapp.com/attachments/1006899385239617587/1050450764557979718/image.png";
    let fake_hm = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let expired = format!("{attachment}?ex=66000000&is=65ff0000&hm={fake_hm}");
    for (url, message) in [(attachment, "assinatura"), (expired.as_str(), "venceu")] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(4)
            .stderr(predicate::str::contains(message))
            .stderr(predicate::str::contains(fake_hm).not())
            .stdout(predicate::str::contains(fake_hm).not());
    }
}

#[test]
fn test_cli_discord_unsupported_routes_fail_closed() {
    for url in [
        "https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png",
        "https://cdn.discordapp.com/stickers/749054660769218631.png",
        "https://cdn.discordapp.com/emojis/1000632669622767686.mp4",
        "https://cdn.discordapp.com/attachments/1/2/setup.exe?ex=ffffffff&is=1&hm=ab",
    ] {
        Command::cargo_bin("savor-cli")
            .unwrap()
            .args(["inspect", url])
            .assert()
            .failure()
            .code(2);
    }
}

#[test]
fn test_cli_extractor_health_and_show_include_discord_midia_publica() {
    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "health", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"discord_midia_publica\""))
        .stdout(predicate::str::contains(
            "cargo test --workspace --locked -- --ignored discord_midia_publica",
        ));

    Command::cargo_bin("savor-cli")
        .unwrap()
        .args(["extractor", "show", "discord_midia_publica"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"discord_midia_publica\""))
        .stdout(predicate::str::contains("\"state\":\"stable\""))
        .stdout(predicate::str::contains(DISCORD_EMOJI_CANARY));
}

/// Servidor HTTP local que responde a cada caminho com o corpo combinado (404 para o resto).
/// Fica aceitando conexões até o fim do processo de teste.
#[allow(clippy::unwrap_used)]
fn serve_paths(bodies: Vec<(&'static str, Vec<u8>)>) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { continue };
            let mut req = [0; 8192];
            let n = socket.read(&mut req).unwrap_or(0);
            let head = String::from_utf8_lossy(&req[..n]);
            let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
            let reply = match bodies.iter().find(|(p, _)| *p == path) {
                Some((_, body)) => {
                    let mut r = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    r.extend_from_slice(body);
                    r
                }
                None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec(),
            };
            let _ = socket.write_all(&reply);
        }
    });
    address
}

fn dash_mpd(with_audio: bool) -> Vec<u8> {
    let audio = if with_audio {
        r#"<AdaptationSet mimeType="audio/mp4" contentType="audio"><Representation id="a1" bandwidth="128000"><SegmentTemplate initialization="a_init.mp4" media="a_$Number$.m4s" duration="2" startNumber="1"/></Representation></AdaptationSet>"#
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT4S"><Period id="p0" start="PT0S"><AdaptationSet mimeType="video/mp4" contentType="video"><Representation id="v1" bandwidth="2000000" width="1280" height="720"><SegmentTemplate initialization="v_init.mp4" media="v_$Number$.m4s" duration="2" startNumber="1"/></Representation></AdaptationSet>{audio}</Period></MPD>"#
    )
    .into_bytes()
}

fn dash_bodies(with_audio: bool) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("/d/vod.mpd", dash_mpd(with_audio)),
        ("/d/v_init.mp4", b"VI_".to_vec()),
        ("/d/v_1.m4s", b"V1_".to_vec()),
        ("/d/v_2.m4s", b"V2_".to_vec()),
        ("/d/a_init.mp4", b"AI_".to_vec()),
        ("/d/a_1.m4s", b"A1_".to_vec()),
        ("/d/a_2.m4s", b"A2_".to_vec()),
    ]
}

/// Baixa `url` pela CLI e devolve os arquivos da pasta de saída (sem subpastas).
#[allow(clippy::unwrap_used)]
fn cli_download(url: &str, extra: &[&str]) -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("jobs.db");
    let output = temp.path().join("output");
    Command::cargo_bin("savor-cli")
        .unwrap()
        .env("SAVOR_STORAGE_URL", &db)
        .env("SAVOR_NETWORK_SSRF_ALLOW_PRIVATE_IPS", "true")
        .args(["download", url])
        .args(extra)
        .arg("--output")
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("completed"));
    (temp, output)
}

#[allow(clippy::unwrap_used)]
fn only_file(dir: &std::path::Path) -> std::path::PathBuf {
    let files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    files[0].clone()
}

/// Link `.mpd` pela CLI: chega ao baixador DASH, conclui e publica o arquivo; a pasta de staging
/// some depois do job concluído. Antes: link `.mpd` não tinha extrator na CLI, e o DASH publicava
/// sozinho e a CLI procurava o arquivo no staging (falhava sempre).
#[test]
fn test_cli_download_dash_manifest_link() {
    let address = serve_paths(dash_bodies(false));
    let (_temp, output) = cli_download(&format!("http://{address}/d/vod.mpd"), &[]);
    let file = only_file(&output);
    assert_eq!(file.extension().and_then(|e| e.to_str()), Some("mp4"));
    assert_eq!(std::fs::read(&file).unwrap(), b"VI_V1_V2_");
    assert!(
        !output.join(".savor-staging").exists(),
        "staging deveria ser apagado depois do job concluído"
    );
}

/// `--format audio` num link `.mpd` com vídeo e áudio: só a faixa de áudio (sem junção).
/// Antes, a política pedida era ignorada dentro do manifesto.
#[test]
fn test_cli_download_dash_manifest_audio_only() {
    let address = serve_paths(dash_bodies(true));
    let (_temp, output) = cli_download(
        &format!("http://{address}/d/vod.mpd"),
        &["--format", "audio"],
    );
    assert_eq!(std::fs::read(only_file(&output)).unwrap(), b"AI_A1_A2_");
}

/// Link `.m3u8` pela CLI: conclui, grava `.ts` e não deixa pedaços (`frag_N.tmp`) no staging.
#[test]
fn test_cli_download_hls_manifest_link() {
    let playlist = b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2.0,\ns1.ts\n#EXTINF:2.0,\ns2.ts\n#EXT-X-ENDLIST\n".to_vec();
    let address = serve_paths(vec![
        ("/h/live.m3u8", playlist),
        ("/h/s1.ts", b"G1".to_vec()),
        ("/h/s2.ts", b"G2".to_vec()),
    ]);
    let (_temp, output) = cli_download(&format!("http://{address}/h/live.m3u8"), &[]);
    let file = only_file(&output);
    assert_eq!(file.extension().and_then(|e| e.to_str()), Some("ts"));
    assert_eq!(std::fs::read(&file).unwrap(), b"G1G2");
    assert!(!output.join(".savor-staging").exists());
}

/// HLS em fMP4 (`EXT-X-MAP`): o arquivo sai `.mp4`, não `.ts`. A extensão vem do conteúdo.
#[test]
fn test_cli_download_hls_fmp4_gets_mp4_extension() {
    let playlist = b"#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\ns1.m4s\n#EXTINF:2.0,\ns2.m4s\n#EXT-X-ENDLIST\n".to_vec();
    let init = b"\0\0\0\x10ftypisom\0\0\0\0".to_vec();
    let address = serve_paths(vec![
        ("/f/v.m3u8", playlist),
        ("/f/init.mp4", init.clone()),
        ("/f/s1.m4s", b"M1".to_vec()),
        ("/f/s2.m4s", b"M2".to_vec()),
    ]);
    let (_temp, output) = cli_download(&format!("http://{address}/f/v.m3u8"), &[]);
    let file = only_file(&output);
    assert_eq!(file.extension().and_then(|e| e.to_str()), Some("mp4"));
    let mut expected = init;
    expected.extend_from_slice(b"M1M2");
    assert_eq!(std::fs::read(&file).unwrap(), expected);
}
