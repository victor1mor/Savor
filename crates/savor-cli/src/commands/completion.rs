use clap::CommandFactory;
use clap_complete::{generate, Shell as ClapShell};
use clap_mangen::Man;
use std::env;
use std::io::{self, Write};
use std::path::PathBuf;

use crate::cli::{Cli, Shell};

pub fn execute(shell: Shell) -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--man-pages") {
        if pos + 1 < args.len() {
            let out_dir = PathBuf::from(&args[pos + 1]);
            std::fs::create_dir_all(&out_dir)?;

            let cmd = Cli::command();
            let mut buffer = Vec::new();
            Man::new(cmd.clone()).render(&mut buffer)?;

            let mut file = std::fs::File::create(out_dir.join("savor.1"))?;
            file.write_all(&buffer)?;
            println!("Man pages geradas em {}", out_dir.display());
            return Ok(());
        }
    }

    let clap_shell = match shell {
        Shell::Bash => ClapShell::Bash,
        Shell::Zsh => ClapShell::Zsh,
        Shell::Fish => ClapShell::Fish,
        Shell::Powershell => ClapShell::PowerShell,
    };

    let mut cmd = Cli::command();
    generate(clap_shell, &mut cmd, "savor", &mut io::stdout());
    Ok(())
}
