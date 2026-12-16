pub const SUCCESS: i32 = 0;
pub const INVALID_USAGE: i32 = 2;
pub const UNSUPPORTED_URL: i32 = 3;
pub const AUTH_REQUIRED: i32 = 4;
pub const CONTENT_BLOCKED: i32 = 5;
pub const NETWORK_FAILURE: i32 = 6;
pub const INTEGRITY_ERROR: i32 = 7;
pub const POST_PROCESSING_ERROR: i32 = 8;
pub const STORAGE_ERROR: i32 = 9;
pub const CANCELLED: i32 = 10;
pub const INTERNAL_ERROR: i32 = 70;

pub fn exit_code_for_error(err: &savor_domain::errors::SavorError) -> i32 {
    use savor_domain::errors::ErrorCategory;
    if matches!(
        err.code.as_str(),
        "TIKTOK_ANTIBOT_CHALLENGE"
            | "TIKTOK_IP_BLOCKED"
            | "VIMEO_CONNECTION_CHECK"
            | "RUMBLE_ACCESS_CHALLENGE"
            | "SOUNDCLOUD_GEO_BLOCKED"
    ) {
        return CONTENT_BLOCKED;
    }
    match err.category {
        ErrorCategory::Input | ErrorCategory::Unsupported | ErrorCategory::Config => INVALID_USAGE,
        ErrorCategory::Auth => AUTH_REQUIRED,
        ErrorCategory::Drm => CONTENT_BLOCKED,
        ErrorCategory::Network
        | ErrorCategory::RateLimit
        | ErrorCategory::Extract
        | ErrorCategory::Format
        | ErrorCategory::Download => NETWORK_FAILURE,
        ErrorCategory::Integrity => INTEGRITY_ERROR,
        ErrorCategory::Media => POST_PROCESSING_ERROR,
        ErrorCategory::Storage => STORAGE_ERROR,
        ErrorCategory::Plugin | ErrorCategory::Internal => INTERNAL_ERROR,
    }
}

pub fn exit_with_error(code: i32, msg: &str) -> ! {
    eprintln!("Erro: {msg}");
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use savor_domain::errors::{ExtractError, SavorError};

    #[test]
    fn test_exit_code_for_error_categories() {
        let auth_required: SavorError =
            ExtractError::AuthenticationRequired("exige login".to_string()).into();
        assert_eq!(exit_code_for_error(&auth_required), AUTH_REQUIRED);

        let checkpoint = SavorError::auth("INSTAGRAM_CHECKPOINT_REQUIRED", "checkpoint");
        assert_eq!(exit_code_for_error(&checkpoint), AUTH_REQUIRED);

        let unreadable_cookies = SavorError::auth("COOKIES_FILE_UNREADABLE", "sem arquivo");
        assert_eq!(exit_code_for_error(&unreadable_cookies), AUTH_REQUIRED);

        let drm: SavorError =
            ExtractError::DrmProtected("ContentProtection Widevine".to_string()).into();
        assert_eq!(exit_code_for_error(&drm), CONTENT_BLOCKED);

        let tiktok_antibot = SavorError::extract("TIKTOK_ANTIBOT_CHALLENGE", "desafio anti-robô");
        assert_eq!(exit_code_for_error(&tiktok_antibot), CONTENT_BLOCKED);

        let tiktok_ip = SavorError::extract("TIKTOK_IP_BLOCKED", "IP bloqueado");
        assert_eq!(exit_code_for_error(&tiktok_ip), CONTENT_BLOCKED);

        let vimeo_check = SavorError::extract("VIMEO_CONNECTION_CHECK", "verificação de conexão");
        assert_eq!(exit_code_for_error(&vimeo_check), CONTENT_BLOCKED);

        let rumble_check = SavorError::extract("RUMBLE_ACCESS_CHALLENGE", "verificação de acesso");
        assert_eq!(exit_code_for_error(&rumble_check), CONTENT_BLOCKED);
        let rumble_denied = SavorError::extract("RUMBLE_ACCESS_DENIED", "HTTP 403");
        assert_eq!(exit_code_for_error(&rumble_denied), NETWORK_FAILURE);

        let soundcloud_geo = SavorError::extract("SOUNDCLOUD_GEO_BLOCKED", "bloqueado no país");
        assert_eq!(exit_code_for_error(&soundcloud_geo), CONTENT_BLOCKED);

        let tiktok_rate = SavorError::rate_limit("TIKTOK_RATE_LIMITED", "HTTP 429");
        assert_eq!(exit_code_for_error(&tiktok_rate), NETWORK_FAILURE);

        let rate_limit = SavorError::rate_limit("INSTAGRAM_RATE_LIMITED", "HTTP 429");
        assert_eq!(exit_code_for_error(&rate_limit), NETWORK_FAILURE);

        let x_rate_limit = SavorError::rate_limit("X_TWITTER_RATE_LIMITED", "HTTP 429");
        assert_eq!(exit_code_for_error(&x_rate_limit), NETWORK_FAILURE);

        let x_server_err = SavorError::network("X_TWITTER_SERVER_ERROR", "HTTP 503");
        assert_eq!(exit_code_for_error(&x_server_err), NETWORK_FAILURE);

        let fb_rate_limit = SavorError::rate_limit("FACEBOOK_RATE_LIMITED", "HTTP 429");
        assert_eq!(exit_code_for_error(&fb_rate_limit), NETWORK_FAILURE);

        let fb_server_err = SavorError::network("FACEBOOK_SERVER_ERROR", "HTTP 503");
        assert_eq!(exit_code_for_error(&fb_server_err), NETWORK_FAILURE);

        let invalid_cookies = SavorError::auth("COOKIES_FILE_INVALID", "malformado");
        assert_eq!(exit_code_for_error(&invalid_cookies), AUTH_REQUIRED);

        let network = SavorError::network("NET_TIMEOUT", "timeout");
        assert_eq!(exit_code_for_error(&network), NETWORK_FAILURE);

        let extract: SavorError = ExtractError::ExtractionFailed("não liberou".to_string()).into();
        assert_eq!(exit_code_for_error(&extract), NETWORK_FAILURE);

        let unsupported: SavorError =
            ExtractError::UnsupportedUrl("https://example.com".to_string()).into();
        assert_eq!(exit_code_for_error(&unsupported), INVALID_USAGE);
    }
}
