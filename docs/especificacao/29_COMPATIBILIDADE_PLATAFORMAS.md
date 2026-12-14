# Compatibilidade de Plataformas

## Alvos Homologados (Fase 23)

O Savor é validado e possui suporte de compilação, testes E2E e esteira de CI para 6 alvos principais:

1. **Linux x86_64 (`x86_64-unknown-linux-gnu`)**:
   - Plataforma padrão de referência.
   - Suporte completo a POSIX paths, XDG Base Directory Specification (`$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`).
   - Binários estáticos e dinâmicos com suporte a SQLite embutido e Wasmtime.

2. **Linux aarch64 (`aarch64-unknown-linux-gnu`)**:
   - Validado via cross-compilação e testes E2E dedicados.
   - Compatível com servidores e ambientes embarcados/SBCs (Raspberry Pi, AWS Graviton, etc.).

3. **Windows x86_64 (`x86_64-pc-windows-msvc`)**:
   - Suporte a caminhos no padrão Win32 (`C:\...`), compartilhamentos de rede UNC (`\\server\share`) e caminhos longos.
   - Sanitização estrita de nomes de dispositivos reservados (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`) e caracteres proibidos (`<`, `>`, `:`, `"`, `/`, `\`, `|`, `?`, `*`).
   - Gestão de processos filhos e encerramento assíncrono via Tokio `kill_on_drop(true)` e detecção de `ffmpeg.exe`/`ffprobe.exe`.
   - Suporte a autocompletion nativo em PowerShell (`Register-ArgumentCompleter`).

4. **Windows ARM64 (`aarch64-pc-windows-msvc`)**:
   - Suporte a dispositivos Windows em arquitetura ARM64 (Qualcomm Snapdragon X Elite, Surface Pro ARM).
   - Resolução de variáveis de ambiente do sistema (`%USERPROFILE%`, `%APPDATA%`, `%LOCALAPPDATA%`, `%ProgramData%`).

5. **macOS x86_64 (`x86_64-apple-darwin`)**:
   - Suporte a Macs legados com processadores Intel.
   - Diretórios de configuração conforme convenção Apple (`~/Library/Application Support/Savor/config.toml` e `/Library/Application Support/Savor`).

6. **macOS Apple Silicon (`aarch64-apple-darwin`)**:
   - Suporte nativo aos chips M1, M2, M3 e M4 da Apple.
   - Autocompletion integrado para shell Zsh (padrão no macOS moderno).

## Portabilidade e Filesystem

- **Sanitização Universal**: Implementada em `savor_domain::paths`, garantindo portabilidade entre SOs com diferentes restrições de filesystem (NTFS, Ext4, Btrfs, APFS).
- **Atomic Rename**: Operações de staging utilizam transição atômica de arquivos dentro do mesmo volume, prevenindo corrupção por escrita parcial.
- **Resolução de Colisão**: Nomes de arquivos com duplicatas recebem sufixos incrementais determinísticos `(1)`, `(2)` de forma idempotente.

## Dependências Nativas e FFmpeg

- **SQLite**: Compilado nativamente com a feature `bundled`, eliminando a necessidade de DLLs/bibliotecas C compartilhadas do sistema hospedeiro.
- **FFmpeg / ffprobe**: Descobertos dinamicamente no `PATH` ou configuráveis via arquivo de configuração. O comando `savor doctor` diagnostica a presença e versão dos binários disponíveis no sistema operacional.
