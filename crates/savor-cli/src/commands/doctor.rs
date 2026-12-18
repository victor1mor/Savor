use crate::exit_codes;
use savor::client::Savor;
use std::env;
use std::fs::File;
use std::io::Write;
use sysinfo::System;

pub async fn execute(json: bool) {
    let mut sys = System::new_all().ok();
    if let Some(sys) = sys.as_mut() {
        sys.refresh_all();
    }

    let db_health = match Savor::builder()
        .config(super::load_config())
        .workers(false)
        .build()
        .await
    {
        Ok(c) => c.health().await.is_ok(),
        Err(_) => false,
    };

    let os_name = System::name().unwrap_or_else(|_| "Unknown".to_string());
    let memory = sys.as_ref().map_or(0, |s| s.total_memory() / 1024 / 1024);
    let cpu_count = sys.as_ref().map_or(0, |s| s.cpus().len());

    let args: Vec<String> = env::args().collect();
    let bundle = args.contains(&"--bundle".to_string());

    let diag = serde_json::json!({
        "os": os_name,
        "memory_mb": memory,
        "cpus": cpu_count,
        "savor_version": env!("CARGO_PKG_VERSION"),
        "db_health": db_health,
    });

    if bundle {
        let file = File::create("savor-diagnostics.zip").unwrap_or_else(|err| {
            exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &err.to_string())
        });
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("diagnostics.json", options)
            .unwrap_or_else(|err| {
                exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &err.to_string())
            });
        let content = serde_json::to_string_pretty(&diag).unwrap_or_else(|err| {
            exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, &err.to_string())
        });
        zip.write_all(content.as_bytes()).unwrap_or_else(|err| {
            exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &err.to_string())
        });
        zip.finish().unwrap_or_else(|err| {
            exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &err.to_string())
        });

        if json {
            crate::json_out::print_object(
                serde_json::json!({"bundle_created": "savor-diagnostics.zip"}),
            );
        } else {
            println!("Bundle gerado e sanitizado salvo em savor-diagnostics.zip");
        }
        return;
    }

    if json {
        crate::json_out::print_object(diag);
    } else {
        println!("Savor Doctor");
        println!("  Sistema: {os_name} ({cpu_count} CPUs, {memory} MB RAM)");
        println!("  Savor Version: {}", env!("CARGO_PKG_VERSION"));
        println!(
            "  Database Health: {}",
            if db_health { "PASS" } else { "FAIL" }
        );
    }

    if !db_health {
        std::process::exit(exit_codes::INTERNAL_ERROR);
    }
}
