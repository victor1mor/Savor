//! Sabor binário `savor-daemon`: entrada do serviço de daemonização.

#![deny(unsafe_code)]

use savor_config::ConfigLoader;
use savor_daemon::{exit_code_for, run_daemon, DaemonOptions};

fn main() {
    let mut opts = DaemonOptions::default();
    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(windows)]
    if args.iter().any(|a| a == "--service") {
        if let Err(e) = savor_daemon::win_service::run_as_windows_service() {
            eprintln!("savor-daemon: falha no serviço: {e}");
            std::process::exit(5);
        }
        std::process::exit(0);
    }

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--bind" => {
                if let Some(v) = iter.next() {
                    opts.bind_override = Some(v);
                }
            }
            "--port" => {
                if let Some(v) = iter.next() {
                    if let Ok(p) = v.parse::<u16>() {
                        opts.port_override = Some(p);
                    }
                }
            }
            "--storage" => {
                if let Some(v) = iter.next() {
                    opts.storage_override = Some(v);
                }
            }
            "--shutdown-after" => {
                if let Some(v) = iter.next() {
                    if let Ok(secs) = v.parse::<u64>() {
                        opts.shutdown_after = Some(std::time::Duration::from_secs(secs));
                    }
                }
            }
            "--config" => {
                // modo de compatibilidade: passa o caminho mas o loader padrão já busca
                let _ = iter.next();
            }
            "--help" | "-h" => {
                print_help();
                return;
            }
            _ => {}
        }
    }

    // Configuração padrão do Savor (savor.toml) quando existir.
    let loader = ConfigLoader::new();
    match loader.load() {
        Ok(cfg) => {
            opts.config = cfg;
        }
        Err(e) => {
            eprintln!("savor-daemon: config padrão em uso (falha ao carregar: {e})");
        }
    }

    match run_daemon(opts) {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("savor-daemon: {e}");
            std::process::exit(exit_code_for(&e));
        }
    }
}

fn print_help() {
    println!(
        "\
savor-daemon — serviço HTTP do Savor

Uso:
  savor-daemon [opções]

Opções:
  --bind <endereço>        Endereço de bind (ex.: 127.0.0.1)
  --port <porta>           Porta HTTP (padrão: 7290)
  --storage <url>          URL de storage (ex.: sqlite:///tmp/savor.db)
  --shutdown-after <seg>   Encerra após o tempo indicado (teste/CI)
  -h, --help               Mostra esta ajuda
"
    );
}
