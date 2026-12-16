//! Módulo central de redação (sanitização) de dados sensíveis do Savor.
//!
//! Garante a remoção/mascaramento de cookies, tokens, credenciais de proxy e query secrets
//! em URLs, headers, strings de configuração e logs para prevenir vazamentos de dados privados.

use url::Url;

/// O caminho ou a consulta podem identificar o autor ou o compartilhamento.
pub fn hide_address(host: &str) -> bool {
    matches!(
        host,
        "1drv.ms"
            | "space.bilibili.com"
            | "bsky.app"
            | "bsky.social"
            | "odysee.com"
            | "cloud.odysee.live"
            | "player.odycdn.com"
    ) || host.ends_with(".bsky.app")
        || host.ends_with(".bsky.network")
        || is_rumble_host(host)
        || is_bilibili_cdn(host)
}

/// Substituição padrão utilizada para mascarar dados sensíveis.
pub const REDACTED_PLACEHOLDER: &str = "[REDIGIDO]";

/// O Rumble também usa caminhos temporários sem parâmetros de consulta.
pub fn is_rumble_host(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    matches!(host, "rumble.com" | "rumble.cloud")
        || host.ends_with(".rumble.com")
        || host.ends_with(".rumble.cloud")
}

/// Palavras-chave sensíveis associadas a segredos, tokens e credenciais.
pub const SENSITIVE_KEYWORDS: &[&str] = &[
    "password",
    "pass",
    "pwd",
    "secret",
    "token",
    "authtoken",
    "access_token",
    "id_token",
    "bearer",
    "cookie",
    "session",
    "sessionid",
    "session_id",
    "session_token",
    "sess",
    "sess_id",
    "sessid",
    "auth",
    "api_key",
    "apikey",
    "key",
    "sig",
    "signature",
    "ticket",
    "jwt",
];

/// Redigidor central configurável para sanitização de dados sensíveis.
#[derive(Debug, Clone, Copy, Default)]
pub struct Redactor;

impl Redactor {
    /// Sanitiza uma string genérica mascarando senhas, tokens, cookies e credenciais em URLs e chave-valor.
    pub fn redact_text(input: &str) -> String {
        let mut result = input.to_string();

        // 1. Redigir user:password@host em URLs
        result = Self::redact_userinfo_in_text(&result);

        // 2. Redigir parâmetros sensíveis em chave=valor ou chave:valor
        for key in SENSITIVE_KEYWORDS {
            let mut idx = 0;
            while idx < result.len() {
                let lower = result.to_lowercase();
                if idx >= lower.len() {
                    break;
                }
                let pos = match lower[idx..].find(key) {
                    Some(p) => p,
                    None => break,
                };

                let actual_pos = idx + pos;
                let start = actual_pos + key.len();

                // Verificar se a palavra-chave não é parte de uma palavra maior alfanumérica prévia (ex: "monkey")
                let prev_is_alphanumeric = if actual_pos > 0 {
                    result[..actual_pos]
                        .chars()
                        .next_back()
                        .map(|c| c.is_alphanumeric() || c == '_')
                        .unwrap_or(false)
                } else {
                    false
                };

                if prev_is_alphanumeric {
                    idx = start;
                    continue;
                }

                let mut replaced = false;

                if start < result.len() {
                    let rest = &result[start..];
                    let seps: &[char] = if key == &"bearer" {
                        &['=', ':', ' ']
                    } else {
                        &['=', ':']
                    };
                    if let Some(sep_idx) = rest.find(seps) {
                        let intermediate = rest[..sep_idx].trim();
                        if intermediate.is_empty()
                            || intermediate
                                .chars()
                                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
                        {
                            let val_start = start + sep_idx + 1;
                            let rest_val = &result[val_start..];
                            let spaces_len = rest_val.len() - rest_val.trim_start().len();
                            let val_begin = val_start + spaces_len;

                            let (mut actual_val_start, is_quoted) =
                                if let Some(q) = result[val_begin..].chars().next() {
                                    if q == '"' || q == '\'' {
                                        (val_begin + 1, Some(q))
                                    } else {
                                        (val_begin, None)
                                    }
                                } else {
                                    (val_begin, None)
                                };

                            if is_quoted.is_none() {
                                let lower_val = result[actual_val_start..].to_lowercase();
                                if lower_val.starts_with("bearer ") {
                                    actual_val_start += 7;
                                } else if lower_val.starts_with("basic ") {
                                    actual_val_start += 6;
                                }
                            }

                            let actual_val_end = if let Some(q) = is_quoted {
                                result[actual_val_start..]
                                    .find(q)
                                    .map(|i| actual_val_start + i)
                                    .unwrap_or(result.len())
                            } else {
                                let val_end_offset = result[actual_val_start..]
                                    .find(|c: char| {
                                        c == '&'
                                            || c == ';'
                                            || c == ' '
                                            || c == '\n'
                                            || c == '\r'
                                            || c == '"'
                                            || c == '\''
                                            || c == '@'
                                    })
                                    .unwrap_or(result[actual_val_start..].len());
                                actual_val_start + val_end_offset
                            };

                            if actual_val_end > actual_val_start {
                                let current_val = &result[actual_val_start..actual_val_end];
                                if current_val != REDACTED_PLACEHOLDER {
                                    result.replace_range(
                                        actual_val_start..actual_val_end,
                                        REDACTED_PLACEHOLDER,
                                    );
                                    replaced = true;
                                    idx = actual_val_start + REDACTED_PLACEHOLDER.len();
                                }
                            }
                        }
                    }
                }

                if !replaced {
                    idx = start;
                }
            }
        }

        result
    }

    /// Redigir especificamente URLs com query secrets ou credenciais de autorização no authority.
    pub fn redact_url(url_str: &str) -> String {
        if let Ok(mut url) = Url::parse(url_str) {
            // O CDN do Dailymotion pode assinar o próprio caminho da mídia.
            if let Some(host) = url.host_str() {
                if is_rumble_host(host) || is_bilibili_cdn(host) {
                    return REDACTED_PLACEHOLDER.to_owned();
                }
                if hide_address(host)
                    || host.ends_with(".dmcdn.net")
                    || (host.ends_with(".dailymotion.com")
                        && !(host == "www.dailymotion.com"
                            && (url.path().starts_with("/video/")
                                || url.path().starts_with("/embed/video/"))))
                {
                    return format!("https://{host}/{REDACTED_PLACEHOLDER}");
                }
            }
            // 1. Redigir user / password do authority (proxy ou http auth)
            if !url.username().is_empty() || url.password().is_some() {
                let username = if url.username().is_empty() {
                    ""
                } else {
                    REDACTED_PLACEHOLDER
                };
                let password = url.password().map(|_| REDACTED_PLACEHOLDER);
                let _ = url.set_username(username);
                let _ = url.set_password(password);
            }

            // 2. Redigir query parameters sensíveis
            let mut pairs_to_keep = Vec::new();
            let mut modified = false;

            for (k, v) in url.query_pairs() {
                let k_lower = k.to_lowercase();
                let is_sensitive = SENSITIVE_KEYWORDS
                    .iter()
                    .any(|&sk| k_lower == sk || k_lower.contains(sk));

                if is_sensitive {
                    pairs_to_keep.push((k.into_owned(), REDACTED_PLACEHOLDER.to_string()));
                    modified = true;
                } else {
                    pairs_to_keep.push((k.into_owned(), v.into_owned()));
                }
            }

            if modified {
                url.query_pairs_mut().clear();
                for (k, v) in pairs_to_keep {
                    url.query_pairs_mut().append_pair(&k, &v);
                }
            }

            url.to_string()
                .replace("%5BREDIGIDO%5D", REDACTED_PLACEHOLDER)
        } else {
            Self::redact_text(url_str)
        }
    }

    /// Redigir um cabeçalho HTTP individual (`Cookie`, `Authorization`, `Proxy-Authorization`, `X-Api-Key`, etc.).
    pub fn redact_header_value(name: &str, value: &str) -> String {
        let name_lower = name.to_lowercase();

        if name_lower == "authorization" || name_lower == "proxy-authorization" {
            if let Some((scheme, _)) = value.split_once(' ') {
                format!("{scheme} {REDACTED_PLACEHOLDER}")
            } else {
                REDACTED_PLACEHOLDER.to_string()
            }
        } else if name_lower == "cookie" || name_lower == "set-cookie" {
            Self::redact_cookie_header(value)
        } else if SENSITIVE_KEYWORDS.iter().any(|&sk| name_lower.contains(sk)) {
            REDACTED_PLACEHOLDER.to_string()
        } else {
            Self::redact_text(value)
        }
    }

    /// Redigir o conteúdo de um valor do cabeçalho `Cookie` ou `Set-Cookie`.
    pub fn redact_cookie_header(cookie_str: &str) -> String {
        let mut parts = Vec::new();

        for pair in cookie_str.split(';') {
            let trimmed = pair.trim();
            if let Some((key, val)) = trimmed.split_once('=') {
                let key_lower = key.trim().to_lowercase();
                let is_sensitive = SENSITIVE_KEYWORDS
                    .iter()
                    .any(|&sk| key_lower == sk || key_lower.contains(sk));

                if is_sensitive {
                    parts.push(format!("{}={}", key.trim(), REDACTED_PLACEHOLDER));
                } else {
                    parts.push(format!("{}={}", key.trim(), val.trim()));
                }
            } else {
                parts.push(trimmed.to_string());
            }
        }

        parts.join("; ")
    }

    /// Redigir lista de pares de cabeçalhos HTTP.
    pub fn redact_headers<S: AsRef<str>>(headers: &[(S, S)]) -> Vec<(String, String)> {
        headers
            .iter()
            .map(|(k, v)| {
                (
                    k.as_ref().to_string(),
                    Self::redact_header_value(k.as_ref(), v.as_ref()),
                )
            })
            .collect()
    }

    /// Auxiliar interno para redigir userinfo (`http://user:pass@host`) em texto plano.
    fn redact_userinfo_in_text(input: &str) -> String {
        let mut result = input.to_string();
        if let Some(scheme_end) = result.find("://") {
            let userinfo_start = scheme_end + 3;
            if let Some(at_rel) = result[userinfo_start..].find('@') {
                let at_pos = userinfo_start + at_rel;
                let userinfo = &result[userinfo_start..at_pos];
                if let Some(colon_rel) = userinfo.find(':') {
                    let pwd_start = userinfo_start + colon_rel + 1;
                    result.replace_range(pwd_start..at_pos, REDACTED_PLACEHOLDER);
                } else {
                    result.replace_range(userinfo_start..at_pos, REDACTED_PLACEHOLDER);
                }
            }
        }
        result
    }
}

/// Função utilitária pública para compatibilidade e facilidade de acesso.
pub fn redact_sensitive_text(input: &str) -> String {
    Redactor::redact_text(input)
}

pub fn is_bilibili_cdn(host: &str) -> bool {
    host == "upos-hz-mirrorakam.akamaized.net" || host.ends_with(".bilivideo.com")
}

/// Alias público para compatibilidade com o módulo `savor-config`.
pub fn redact_sensitive_info(input: &str) -> String {
    Redactor::redact_text(input)
}

/// Função utilitária pública para sanitização de URLs.
pub fn redact_url(url_str: &str) -> String {
    Redactor::redact_url(url_str)
}

/// Função utilitária pública para redação de headers HTTP.
pub fn redact_headers<S: AsRef<str>>(headers: &[(S, S)]) -> Vec<(String, String)> {
    Redactor::redact_headers(headers)
}

/// Função utilitária pública para redação do valor do cabeçalho Cookie.
pub fn redact_cookie_header(cookie_str: &str) -> String {
    Redactor::redact_cookie_header(cookie_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dailymotion_hides_temporary_media_paths() {
        for host in ["stream.dailymotion.com", "media.dmcdn.net"] {
            let redacted =
                Redactor::redact_url(&format!("https://{host}/temporary/sample.ts?part=3"));
            assert_eq!(redacted, format!("https://{host}/{REDACTED_PLACEHOLDER}"));
        }
    }

    #[test]
    fn test_redact_url_query_secrets() {
        let raw = "https://stream.example.com/live.m3u8?token=secret123&sig=abc987&v=1080p";
        let redacted = redact_url(raw);
        assert!(redacted.contains("token=%5BREDIGIDO%5D") || redacted.contains("token=[REDIGIDO]"));
        assert!(redacted.contains("sig=%5BREDIGIDO%5D") || redacted.contains("sig=[REDIGIDO]"));
        assert!(redacted.contains("v=1080p"));
        assert!(!redacted.contains("secret123"));
        assert!(!redacted.contains("abc987"));
    }

    #[test]
    fn test_redact_url_userinfo() {
        let raw = "http://user:secret_pass@proxy.example.com:8080/path";
        let redacted = redact_url(raw);
        assert!(!redacted.contains("secret_pass"));
        assert!(redacted.contains("[REDIGIDO]"));
    }

    #[test]
    fn test_redact_cookie_header() {
        let raw = "session_id=secret_sess_999; theme=dark; auth=bearer_token_abc";
        let redacted = Redactor::redact_cookie_header(raw);
        assert!(!redacted.contains("secret_sess_999"));
        assert!(!redacted.contains("bearer_token_abc"));
        assert!(redacted.contains("session_id=[REDIGIDO]"));
        assert!(redacted.contains("theme=dark"));
        assert!(redacted.contains("auth=[REDIGIDO]"));
    }

    #[test]
    fn test_redact_headers() {
        let headers = vec![
            ("Authorization", "Bearer secret_bearer_token"),
            ("Proxy-Authorization", "Basic dXNlcjpwYXNz"),
            ("Cookie", "session=12345"),
            ("User-Agent", "Savor/1.0"),
            ("X-Api-Key", "my_secret_api_key"),
        ];

        let redacted = redact_headers(&headers);
        assert_eq!(
            redacted[0],
            ("Authorization".into(), "Bearer [REDIGIDO]".into())
        );
        assert_eq!(
            redacted[1],
            ("Proxy-Authorization".into(), "Basic [REDIGIDO]".into())
        );
        assert_eq!(redacted[2], ("Cookie".into(), "session=[REDIGIDO]".into()));
        assert_eq!(redacted[3], ("User-Agent".into(), "Savor/1.0".into()));
        assert_eq!(redacted[4], ("X-Api-Key".into(), "[REDIGIDO]".into()));
    }

    #[test]
    fn test_redact_text_generic() {
        let text = "Erro ao conectar com http://admin:p@ss123@127.0.0.1:8080 usando token=xyz_token_456 e password: my_password";
        let redacted = redact_sensitive_text(text);
        assert!(!redacted.contains("p@ss123"));
        assert!(!redacted.contains("xyz_token_456"));
        assert!(!redacted.contains("my_password"));
        assert!(redacted.contains("[REDIGIDO]"));
    }
}
