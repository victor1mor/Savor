#![deny(unsafe_code)]

//! Gerenciamento de perfis de autenticação, validação, importação e remoção de cookies Netscape.

use std::fs;
use std::path::{Path, PathBuf};

use savor_domain::errors::{SavorError, SavorResult};
use savor_net::http_client::HttpClient;

use crate::netscape::{NetscapeCookieAuth, NetscapeCookieParseSummary, NetscapeCookieParser};
use crate::tester::{AuthTestResult, AuthTester};

/// Representa um perfil de autenticação de cookies Netscape armazenado localmente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthProfile {
    /// Nome identificador do perfil (ex: "personal", "work").
    pub name: String,
    /// Caminho do arquivo de cookies Netscape associado a este perfil.
    pub file_path: PathBuf,
    /// Quantidade de cookies válidos e ativos.
    pub cookie_count: usize,
    /// Quantidade de cookies expirados no momento da análise.
    pub expired_count: usize,
    /// Indica se o arquivo possui permissões restritas (acesso restrito pelo SO quando suportado).
    pub has_restricted_permissions: bool,
}

/// Gerenciador de perfis de autenticação de cookies Netscape.
#[derive(Debug, Clone)]
pub struct ProfileManager {
    base_dir: PathBuf,
}

impl ProfileManager {
    /// Cria um novo `ProfileManager` com o diretório base especificado para armazenamento dos perfis.
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
        }
    }

    /// Retorna o caminho do diretório base onde os perfis são salvos.
    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    /// Valida a estrutura e conteúdo de um arquivo de cookies no formato Netscape sem importá-lo.
    pub fn validate_file(&self, source_path: &Path) -> SavorResult<NetscapeCookieParseSummary> {
        if !source_path.exists() {
            return Err(SavorError::auth(
                "AUTH_FILE_NOT_FOUND",
                format!(
                    "Arquivo de cookies não encontrado: '{}'",
                    source_path.display()
                ),
            ));
        }

        if !source_path.is_file() {
            return Err(SavorError::auth(
                "AUTH_INVALID_FILE_TYPE",
                format!(
                    "O caminho especificado não é um arquivo: '{}'",
                    source_path.display()
                ),
            ));
        }

        let content = fs::read_to_string(source_path).map_err(|e| {
            SavorError::auth(
                "AUTH_FILE_READ_FAILED",
                format!("Falha ao ler arquivo de cookies: {e}"),
            )
        })?;

        let parser = NetscapeCookieParser::new();
        let parse_result = parser.parse(&content, None)?;
        Ok(parse_result.summary)
    }

    /// Importa um arquivo de cookies Netscape criando uma cópia com permissões restritas no diretório de perfis.
    ///
    /// O arquivo de origem não é alterado de forma alguma.
    pub fn import_profile(&self, name: &str, source_path: &Path) -> SavorResult<AuthProfile> {
        validate_profile_name(name)?;

        // Valida integridade do arquivo fonte antes de copiar
        self.validate_file(source_path)?;

        // Garante que o diretório de destino existe
        if !self.base_dir.exists() {
            fs::create_dir_all(&self.base_dir).map_err(|e| {
                SavorError::auth(
                    "AUTH_DIR_CREATE_FAILED",
                    format!("Falha ao criar diretório de perfis de autenticação: {e}"),
                )
            })?;
        }

        let dest_path = self.profile_file_path(name);

        // Copia o arquivo fonte para o destino de perfis (origem não é alterada)
        fs::copy(source_path, &dest_path).map_err(|e| {
            SavorError::auth(
                "AUTH_PROFILE_COPY_FAILED",
                format!(
                    "Falha ao copiar arquivo para o perfil '{}': {e}",
                    dest_path.display()
                ),
            )
        })?;

        // Aplica permissões restritas no arquivo copiado
        set_restricted_permissions(&dest_path)?;

        self.get_profile(name)
    }

    /// Lista todos os perfis de autenticação válidos armazenados no diretório base.
    pub fn list_profiles(&self) -> SavorResult<Vec<AuthProfile>> {
        if !self.base_dir.exists() {
            return Ok(Vec::new());
        }

        let entries = fs::read_dir(&self.base_dir).map_err(|e| {
            SavorError::auth(
                "AUTH_DIR_READ_FAILED",
                format!("Falha ao ler diretório de perfis: {e}"),
            )
        })?;

        let mut profiles = Vec::new();

        for entry in entries {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };

            let path = entry.path();
            if !path.is_file() {
                continue;
            }

            if let Some(filename) = path.file_name().and_then(|n| n.to_str()) {
                if let Some(profile_name) = filename.strip_suffix(".cookies.txt") {
                    if validate_profile_name(profile_name).is_ok() {
                        if let Ok(profile) = self.get_profile(profile_name) {
                            profiles.push(profile);
                        }
                    }
                }
            }
        }

        profiles.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(profiles)
    }

    /// Obtém os detalhes de um perfil existente.
    pub fn get_profile(&self, name: &str) -> SavorResult<AuthProfile> {
        validate_profile_name(name)?;

        let file_path = self.profile_file_path(name);
        if !file_path.exists() {
            return Err(SavorError::auth(
                "AUTH_PROFILE_NOT_FOUND",
                format!("Perfil de autenticação '{name}' não foi encontrado"),
            ));
        }

        let content = fs::read_to_string(&file_path).map_err(|e| {
            SavorError::auth(
                "AUTH_FILE_READ_FAILED",
                format!("Falha ao ler arquivo do perfil '{name}': {e}"),
            )
        })?;

        let parser = NetscapeCookieParser::new();
        let parse_result = parser.parse(&content, None)?;
        let has_restricted_permissions = check_restricted_permissions(&file_path);

        Ok(AuthProfile {
            name: name.to_string(),
            file_path,
            cookie_count: parse_result.summary.parsed_count,
            expired_count: parse_result.summary.expired_count,
            has_restricted_permissions,
        })
    }

    /// Carrega a autenticação Netscape correspondente a um perfil existente.
    pub fn load_profile_auth(&self, name: &str) -> SavorResult<NetscapeCookieAuth> {
        validate_profile_name(name)?;
        let file_path = self.profile_file_path(name);
        if !file_path.exists() {
            return Err(SavorError::auth(
                "AUTH_PROFILE_NOT_FOUND",
                format!("Perfil de autenticação '{name}' não foi encontrado"),
            ));
        }
        NetscapeCookieAuth::from_file(file_path, None)
    }

    /// Executa um teste de verificação da autenticação de um perfil existente contra uma URL.
    pub async fn test_profile(
        &self,
        name: &str,
        url: &str,
        client: &impl HttpClient,
    ) -> SavorResult<AuthTestResult> {
        let auth = self.load_profile_auth(name)?;
        let tester = AuthTester::new();
        tester.test_auth(&auth, url, client, Some(name)).await
    }

    /// Remove um perfil de autenticação e apaga o seu arquivo do diretório base.
    pub fn remove_profile(&self, name: &str) -> SavorResult<()> {
        validate_profile_name(name)?;

        let file_path = self.profile_file_path(name);
        if !file_path.exists() {
            return Err(SavorError::auth(
                "AUTH_PROFILE_NOT_FOUND",
                format!("Perfil de autenticação '{name}' não foi encontrado para remoção"),
            ));
        }

        fs::remove_file(&file_path).map_err(|e| {
            SavorError::auth(
                "AUTH_PROFILE_REMOVE_FAILED",
                format!("Falha ao remover arquivo do perfil '{name}': {e}"),
            )
        })?;

        Ok(())
    }

    fn profile_file_path(&self, name: &str) -> PathBuf {
        self.base_dir.join(format!("{name}.cookies.txt"))
    }
}

/// Valida o nome do perfil garantindo que seja um identificador seguro.
fn validate_profile_name(name: &str) -> SavorResult<()> {
    if name.is_empty() {
        return Err(SavorError::auth(
            "AUTH_INVALID_PROFILE_NAME",
            "O nome do perfil não pode ser vazio",
        ));
    }

    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(SavorError::auth(
            "AUTH_INVALID_PROFILE_NAME",
            format!(
                "Nome de perfil inválido '{name}'. Deve conter apenas caracteres alfanuméricos, '_' ou '-'"
            ),
        ));
    }

    Ok(())
}

#[cfg(unix)]
fn set_restricted_permissions(path: &Path) -> SavorResult<()> {
    use std::os::unix::fs::PermissionsExt;
    let permissions = fs::Permissions::from_mode(0o600);
    fs::set_permissions(path, permissions).map_err(|e| {
        SavorError::auth(
            "AUTH_PERMISSION_SET_FAILED",
            format!(
                "Falha ao definir permissões restritas em '{}': {e}",
                path.display()
            ),
        )
    })
}

#[cfg(not(unix))]
fn set_restricted_permissions(_path: &Path) -> SavorResult<()> {
    Ok(())
}

#[cfg(unix)]
fn check_restricted_permissions(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(metadata) = fs::metadata(path) {
        let mode = metadata.permissions().mode();
        (mode & 0o077) == 0
    } else {
        false
    }
}

#[cfg(not(unix))]
fn check_restricted_permissions(path: &Path) -> bool {
    path.exists()
}
