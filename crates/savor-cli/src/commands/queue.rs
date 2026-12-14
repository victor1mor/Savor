use crate::cli::QueueAction;
use crate::exit_codes;
use savor::client::Savor;
use savor_domain::ids::JobId;

pub async fn execute(action: QueueAction, json: bool) {
    let client = match Savor::builder()
        .config(super::load_config())
        .workers(false)
        .build()
        .await
    {
        Ok(c) => c,
        Err(e) => exit_codes::exit_with_error(
            exit_codes::INTERNAL_ERROR,
            &format!("Erro ao conectar Savor Engine: {e}"),
        ),
    };

    match action {
        QueueAction::List => match client.list_jobs(100, 0).await {
            Ok(jobs) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string(&jobs).unwrap_or_else(|err| {
                            exit_codes::exit_with_error(
                                exit_codes::INTERNAL_ERROR,
                                &err.to_string(),
                            )
                        })
                    );
                } else if jobs.is_empty() {
                    println!("Nenhum job na fila.");
                } else {
                    println!("Jobs na fila ({}):", jobs.len());
                    for job in jobs {
                        println!(
                            "- [{:?}] {} (prioridade: {})",
                            job.state, job.id, job.priority
                        );
                    }
                }
            }
            Err(e) => exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, &e.to_string()),
        },
        QueueAction::Show { id } => {
            let jid = JobId::parse(&id).unwrap_or_else(|_| {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "ID de Job inválido");
            });
            match client.get_job(&jid).await {
                Ok(Some(job)) => {
                    if json {
                        crate::json_out::print_object(serde_json::to_value(&job).unwrap_or_else(
                            |err| {
                                exit_codes::exit_with_error(
                                    exit_codes::INTERNAL_ERROR,
                                    &err.to_string(),
                                )
                            },
                        ));
                    } else {
                        println!("Job: {}", job.id);
                        println!("Estado: {:?}", job.state);
                    }
                }
                Ok(None) => {
                    exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Job não encontrado")
                }
                Err(e) => exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, &e.to_string()),
            }
        }
        QueueAction::Pause { id } => {
            let jid = JobId::parse(&id).unwrap_or_else(|_| {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "ID inválido")
            });
            match client.pause(&jid).await {
                Ok(true) => {
                    if json {
                        crate::json_out::print_object(
                            serde_json::json!({"status": "paused", "id": id}),
                        );
                    } else {
                        println!("Job {id} pausado com sucesso.");
                    }
                }
                _ => exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, "Falha ao pausar Job"),
            }
        }
        QueueAction::Resume { id } => {
            let jid = JobId::parse(&id).unwrap_or_else(|_| {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "ID inválido")
            });
            match client.resume(&jid).await {
                Ok(true) => {
                    if json {
                        crate::json_out::print_object(
                            serde_json::json!({"status": "resumed", "id": id}),
                        );
                    } else {
                        println!("Job {id} retomado com sucesso.");
                    }
                }
                _ => {
                    exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, "Falha ao retomar Job")
                }
            }
        }
        QueueAction::Cancel { id } => {
            let jid = JobId::parse(&id).unwrap_or_else(|_| {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "ID inválido")
            });
            match client.cancel(&jid).await {
                Ok(true) => {
                    if json {
                        crate::json_out::print_object(
                            serde_json::json!({"status": "cancelled", "id": id}),
                        );
                    } else {
                        println!("Job {id} cancelado com sucesso.");
                    }
                }
                _ => {
                    exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, "Falha ao cancelar Job")
                }
            }
        }
        QueueAction::Retry { id } => {
            let jid = JobId::parse(&id).unwrap_or_else(|_| {
                exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "ID inválido")
            });
            match client.retry(&jid).await {
                Ok(true) => {
                    if json {
                        crate::json_out::print_object(
                            serde_json::json!({"status": "retried", "id": id}),
                        );
                    } else {
                        println!("Job {id} re-enfileirado com sucesso.");
                    }
                }
                _ => exit_codes::exit_with_error(
                    exit_codes::INTERNAL_ERROR,
                    "Falha ao re-enfileirar Job",
                ),
            }
        }
    }
}
