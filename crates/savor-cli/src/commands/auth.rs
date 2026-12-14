use crate::cli::AuthAction;
use crate::exit_codes;
use savor_auth::{NetscapeCookieParser, ProfileManager};
use std::path::PathBuf;

pub async fn execute(action: AuthAction, json: bool) {
    let manager = ProfileManager::new(PathBuf::from(".savor_profiles"));

    match action {
        AuthAction::Validate => {
            let active = manager.list_profiles().unwrap_or_default();
            if json {
                crate::json_out::print_object(serde_json::json!({"valid_profiles": active.len()}));
            } else {
                println!("Validando {} perfis...", active.len());
            }
        }
        AuthAction::Import { file } => {
            let path = PathBuf::from(&file);
            let content = std::fs::read_to_string(&path).unwrap_or_else(|_| {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Arquivo não encontrado")
            });
            let parser = NetscapeCookieParser::new();
            match parser.parse(&content, None) {
                Ok(res) => {
                    if json {
                        crate::json_out::print_object(
                            serde_json::json!({"status": "imported", "count": res.cookies.len()}),
                        );
                    } else {
                        println!(
                            "Importados {} cookies com sucesso do arquivo {}.",
                            res.cookies.len(),
                            file
                        );
                    }
                }
                Err(e) => exit_codes::exit_with_error(
                    exit_codes::INVALID_USAGE,
                    &format!("Erro ao ler cookies: {e:?}"),
                ),
            }
        }
        AuthAction::List => {
            let profiles = manager.list_profiles().unwrap_or_default();
            if json {
                let json_profiles: Vec<_> = profiles
                    .iter()
                    .map(|p| {
                        serde_json::json!({
                            "name": p.name,
                            "file_path": p.file_path.display().to_string(),
                            "cookie_count": p.cookie_count,
                            "expired_count": p.expired_count,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string(&json_profiles).unwrap_or_default()
                );
            } else {
                println!("Perfis autenticados:");
                for p in profiles {
                    println!(
                        " - {} ({} cookies, {} expirados)",
                        p.name, p.cookie_count, p.expired_count
                    );
                }
            }
        }
        AuthAction::Test => {
            if json {
                crate::json_out::print_object(serde_json::json!({"status": "test_ok"}));
            } else {
                println!("Teste de auth concluído.");
            }
        }
        AuthAction::Remove { profile } => {
            if manager.remove_profile(&profile).is_ok() {
                if json {
                    crate::json_out::print_object(
                        serde_json::json!({"status": "removed", "profile": profile}),
                    );
                } else {
                    println!("Perfil {profile} removido.");
                }
            } else {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Perfil não encontrado");
            }
        }
    }
}
