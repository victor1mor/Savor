#![deny(unsafe_code)]

//! Implementação do parser e modelo de cookies no formato Netscape (`cookies.txt`).

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use savor_domain::errors::{SavorError, SavorResult};
use savor_net::http_client::{HttpRequest, HttpResponse};

use crate::jar::CookieJar;
use crate::provider::AuthProvider;

use std::fmt;

/// Estrutura que representa um cookie no formato Netscape/Mozilla.
#[derive(Clone, PartialEq, Eq)]
pub struct NetscapeCookie {
    /// Domínio ao qual o cookie se aplica (ex: ".example.com" ou "example.com").
    pub domain: String,
    /// Se o cookie é válido para todos os subdomínios do domínio especificado.
    pub include_subdomains: bool,
    /// Caminho da URL para o qual o cookie é válido (ex: "/").
    pub path: String,
    /// Indica se a transmissão do cookie requer conexão segura (HTTPS).
    pub secure: bool,
    /// Timestamp Unix (em segundos) de expiração do cookie. 0 indica cookie de sessão.
    pub expires: i64,
    /// Nome do cookie.
    pub name: String,
    /// Valor do cookie (preservado sem normalização destrutiva).
    pub value: String,
    /// Indica se o cookie possui o atributo HttpOnly.
    pub http_only: bool,
}

impl fmt::Debug for NetscapeCookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetscapeCookie")
            .field("domain", &self.domain)
            .field("include_subdomains", &self.include_subdomains)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("expires", &self.expires)
            .field("name", &self.name)
            .field("value", &"[REDIGIDO]")
            .field("http_only", &self.http_only)
            .finish()
    }
}

impl NetscapeCookie {
    /// Verifica se o cookie está expirado com base no timestamp de referência fornecido.
    pub fn is_expired(&self, current_timestamp: i64) -> bool {
        self.expires > 0 && self.expires < current_timestamp
    }
}

/// Resumo estatístico do parsing de cookies Netscape (sem expor segredos).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetscapeCookieParseSummary {
    /// Total de cookies válidos e não expirados extraídos com sucesso.
    pub parsed_count: usize,
    /// Total de cookies expirados descartados durante o parsing.
    pub expired_count: usize,
    /// Total de linhas de comentário ou vazias ignoradas.
    pub comment_count: usize,
}

/// Resultado retornado ao realizar o parsing de um arquivo/conteúdo de cookies Netscape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetscapeCookieParseResult {
    /// Lista de cookies ativos e válidos.
    pub cookies: Vec<NetscapeCookie>,
    /// Resumo quantitativo da operação.
    pub summary: NetscapeCookieParseSummary,
}

/// Parser soberano de arquivos de cookies no formato Netscape/Mozilla.
#[derive(Debug, Clone, Default)]
pub struct NetscapeCookieParser;

impl NetscapeCookieParser {
    /// Cria uma nova instância de `NetscapeCookieParser`.
    pub fn new() -> Self {
        Self
    }

    /// Analisa o conteúdo textual no formato Netscape utilizando o tempo de referência opcional.
    ///
    /// Se `reference_time` for `None`, utiliza o timestamp atual do sistema.
    pub fn parse(
        &self,
        content: &str,
        reference_time: Option<i64>,
    ) -> SavorResult<NetscapeCookieParseResult> {
        let now = reference_time.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64
        });

        let mut cookies = Vec::new();
        let mut summary = NetscapeCookieParseSummary::default();

        for (idx, line) in content.lines().enumerate() {
            let line_num = idx + 1;
            let trimmed = line.trim_end_matches(['\r', '\n']);

            // Linha vazia ou composta apenas por espaços em branco
            if trimmed.trim().is_empty() {
                summary.comment_count += 1;
                continue;
            }

            // Comentário regular (linha que começa por # mas NÃO por #HttpOnly_)
            if trimmed.starts_with('#') && !trimmed.starts_with("#HttpOnly_") {
                summary.comment_count += 1;
                continue;
            }

            // Trata atributo HttpOnly
            let (raw_line, http_only) = if let Some(stripped) = trimmed.strip_prefix("#HttpOnly_") {
                (stripped, true)
            } else {
                (trimmed, false)
            };

            // Divide estritamente por caractere TAB (\t)
            let fields: Vec<&str> = raw_line.split('\t').collect();
            if fields.len() != 7 {
                return Err(SavorError::auth(
                    "AUTH_NETSCAPE_INVALID_LINE",
                    format!(
                        "Linha {}: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados {}",
                        line_num,
                        fields.len()
                    ),
                ));
            }

            let domain = fields[0].trim();
            if domain.is_empty() {
                return Err(SavorError::auth(
                    "AUTH_NETSCAPE_INVALID_DOMAIN",
                    format!("Linha {line_num}: campo 'domain' não pode ser vazio"),
                ));
            }

            let include_subdomains = match fields[1].trim().to_ascii_uppercase().as_str() {
                "TRUE" => true,
                "FALSE" => false,
                _ => {
                    return Err(SavorError::auth(
                        "AUTH_NETSCAPE_INVALID_SUBDOMAINS",
                        format!(
                            "Linha {}: campo 'include_subdomains' deve ser 'TRUE' ou 'FALSE', encontrado '{}'",
                            line_num, fields[1]
                        ),
                    ));
                }
            };

            let path = fields[2].trim();
            if path.is_empty() {
                return Err(SavorError::auth(
                    "AUTH_NETSCAPE_INVALID_PATH",
                    format!("Linha {line_num}: campo 'path' não pode ser vazio"),
                ));
            }

            let secure = match fields[3].trim().to_ascii_uppercase().as_str() {
                "TRUE" => true,
                "FALSE" => false,
                _ => {
                    return Err(SavorError::auth(
                        "AUTH_NETSCAPE_INVALID_SECURE",
                        format!(
                            "Linha {}: campo 'secure' deve ser 'TRUE' ou 'FALSE', encontrado '{}'",
                            line_num, fields[3]
                        ),
                    ));
                }
            };

            let expires = fields[4].trim().parse::<i64>().map_err(|_| {
                SavorError::auth(
                    "AUTH_NETSCAPE_INVALID_EXPIRES",
                    format!(
                        "Linha {}: campo 'expires' deve ser um inteiro válido de timestamp unix, encontrado '{}'",
                        line_num, fields[4]
                    ),
                )
            })?;

            let name = fields[5].trim();
            if name.is_empty() {
                return Err(SavorError::auth(
                    "AUTH_NETSCAPE_INVALID_NAME",
                    format!("Linha {line_num}: campo 'name' do cookie não pode ser vazio"),
                ));
            }

            // O valor do cookie NÃO deve sofrer normalização destrutiva
            let value = fields[6].to_string();

            let cookie = NetscapeCookie {
                domain: domain.to_string(),
                include_subdomains,
                path: path.to_string(),
                secure,
                expires,
                name: name.to_string(),
                value,
                http_only,
            };

            if cookie.is_expired(now) {
                summary.expired_count += 1;
            } else {
                summary.parsed_count += 1;
                cookies.push(cookie);
            }
        }

        Ok(NetscapeCookieParseResult { cookies, summary })
    }
}

/// Provedor de autenticação baseado em cookies no formato Netscape/Mozilla.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetscapeCookieAuth {
    jar: CookieJar,
}

impl NetscapeCookieAuth {
    /// Cria uma nova autenticação Netscape com o `CookieJar` fornecido.
    pub fn new(jar: CookieJar) -> Self {
        Self { jar }
    }

    /// Carrega e analisa um arquivo de cookies Netscape no caminho especificado.
    pub fn from_file(path: impl AsRef<Path>, reference_time: Option<i64>) -> SavorResult<Self> {
        let content = fs::read_to_string(path.as_ref()).map_err(|e| {
            SavorError::auth(
                "AUTH_NETSCAPE_FILE_READ_FAILED",
                format!("Falha ao ler arquivo de cookies Netscape: {e}"),
            )
        })?;
        Self::from_content(&content, reference_time)
    }

    /// Analisa o conteúdo de cookies Netscape diretamente a partir de uma string.
    pub fn from_content(content: &str, reference_time: Option<i64>) -> SavorResult<Self> {
        let parser = NetscapeCookieParser::new();
        let parse_res = parser.parse(content, reference_time)?;
        let jar = CookieJar::from_cookies(parse_res.cookies);
        Ok(Self::new(jar))
    }

    /// Retorna uma referência imutável para o `CookieJar` interno.
    pub fn jar(&self) -> &CookieJar {
        &self.jar
    }
}

impl AuthProvider for NetscapeCookieAuth {
    fn name(&self) -> &str {
        "netscape"
    }

    fn apply_auth(&self, request: &mut HttpRequest) -> SavorResult<()> {
        if let Some(header_val) = self.jar.cookie_header_for_url(&request.url, None) {
            request.headers.insert("Cookie", header_val);
        }
        Ok(())
    }

    fn process_response(&self, _response: &HttpResponse) -> SavorResult<()> {
        Ok(())
    }

    fn cookies_for_url(&self, url: &str) -> Vec<String> {
        self.jar
            .matches_url(url, None)
            .into_iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect()
    }

    fn cookie_count(&self) -> usize {
        self.jar.len()
    }

    fn is_anonymous(&self) -> bool {
        false
    }
}
