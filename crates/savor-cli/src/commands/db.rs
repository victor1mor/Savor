use crate::cli::DbAction;
use crate::exit_codes;
use savor::client::Savor;
use std::path::Path;

pub async fn execute(action: DbAction, json: bool) {
    let client = match Savor::builder()
        .config(super::load_config())
        .workers(false)
        .build()
        .await
    {
        Ok(c) => c,
        Err(e) => {
            exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, &format!("Erro SQLite: {e}"))
        }
    };

    match action {
        DbAction::Status => match client.health().await {
            Ok(_) => {
                if json {
                    crate::json_out::print_object(serde_json::json!({"db_health": "ok"}));
                } else {
                    println!("Banco de Dados Savor: Íntegro e Operacional.");
                }
            }
            Err(e) => exit_codes::exit_with_error(exit_codes::INTEGRITY_ERROR, &e.to_string()),
        },
        DbAction::Backup { path } => {
            let dest = Path::new(&path);
            match client.storage.backup(dest) {
                Ok(_) => {
                    if json {
                        crate::json_out::print_object(
                            serde_json::json!({"status": "backup_success", "path": path}),
                        );
                    } else {
                        println!("Backup salvo em {path}.");
                    }
                }
                Err(e) => exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()),
            }
        }
        DbAction::Check => match client.storage.integrity_check() {
            Ok(true) => {
                if json {
                    crate::json_out::print_object(serde_json::json!({"integrity": "pass"}));
                } else {
                    println!("Integrity check (PRAGMA): PASS.");
                }
            }
            _ => exit_codes::exit_with_error(
                exit_codes::INTEGRITY_ERROR,
                "Banco de dados corrompido!",
            ),
        },
        DbAction::Vacuum => match client.storage.vacuum() {
            Ok(_) => {
                if json {
                    crate::json_out::print_object(serde_json::json!({"status": "vacuum_success"}));
                } else {
                    println!("Vacuum completo. Banco de dados otimizado.");
                }
            }
            Err(e) => exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()),
        },
    }
}
