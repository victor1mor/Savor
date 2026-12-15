use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(name = "savor")]
#[command(about = "Savor CLI - Advanced Media Downloader", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Retorna a saída em formato JSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Executa as operações sem modificar o estado ou baixar arquivos
    #[arg(long, global = true)]
    pub dry_run: bool,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Baixa a mídia da URL especificada
    Download {
        /// Uma ou mais URLs para baixar
        #[arg(required = true)]
        urls: Vec<String>,

        /// Diretório de saída
        #[arg(long, short = 'o')]
        output: Option<String>,

        /// Política de formato (ex: best, worst, audio)
        #[arg(long)]
        format: Option<String>,

        /// Caminho para arquivo de cookies no formato Netscape (cookies.txt)
        #[arg(long)]
        cookies: Option<String>,

        /// Duração em segundos para gravar uma live, em segmentos inteiros (sem limite, use Ctrl+C)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        live_duration: Option<u64>,

        /// Número máximo de downloads simultâneos
        #[arg(long)]
        concurrency: Option<usize>,
    },

    /// Inspeciona as propriedades de uma URL sem baixar
    Inspect { url: String },

    /// Lista os formatos disponíveis para uma URL
    Formats { url: String },

    /// Comandos da fila de downloads
    Queue {
        #[command(subcommand)]
        action: QueueAction,
    },

    /// Comandos de autenticação
    Auth {
        #[command(subcommand)]
        action: AuthAction,
    },

    /// Comandos de configuração
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Comandos do extrator (extractor)
    Extractor {
        #[command(subcommand)]
        action: ExtractorAction,
    },

    /// Comandos de banco de dados (estado)
    Db {
        #[command(subcommand)]
        action: DbAction,
    },

    /// Executa diagnósticos do sistema
    Doctor,

    /// Comandos do daemon em background
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },

    /// Gera scripts de autocompletion
    Completion {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Subcommand)]
pub enum QueueAction {
    List,
    Show { id: String },
    Pause { id: String },
    Resume { id: String },
    Cancel { id: String },
    Retry { id: String },
}

#[derive(Subcommand)]
pub enum AuthAction {
    Validate,
    Import { file: String },
    List,
    Test,
    Remove { profile: String },
}

#[derive(Subcommand)]
pub enum ConfigAction {
    Show,
    Validate,
    Paths,
}

#[derive(Subcommand)]
pub enum ExtractorAction {
    List,
    Show { id: String },
    Health,
    Test { url: String },
}

#[derive(Subcommand)]
pub enum DbAction {
    Status,
    Backup { path: String },
    Check,
    Vacuum,
}

#[derive(Subcommand)]
pub enum DaemonAction {
    Start,
    Stop,
    Status,
}

#[derive(ValueEnum, Clone)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    Powershell,
}
