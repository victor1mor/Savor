# Runbook Operacional

Este runbook descreve procedimentos que funcionam **hoje** na CLI `savor-cli` (ou `cargo run -p savor-cli -- <comando>` enquanto não há pacote instalado como `savor` no `PATH`) e registra explicitamente o que ainda não existe. As sessões `S0195` (schemas v1/migrations) e `S0197` (release candidate/soak) ainda estão pendentes.

> **Nota de execução:** nos exemplos abaixo onde aparece `savor ...`, execute no ambiente de desenvolvimento como `target\debug\savor-cli.exe ...` (Windows), `./target/debug/savor-cli ...` (Linux/macOS) ou `cargo run -p savor-cli -- ...`.

---

## 1. Diagnóstico inicial

Execute os comandos de verificação nesta ordem:

```text
savor doctor
savor config paths
savor config validate
savor db status
savor db check
savor extractor health
savor queue list
```

Para saída estruturada em automação, adicione `--json` a qualquer comando acima.

O que **ainda não existe** no diagnóstico atual:

- `savor doctor --bundle`: o código de `doctor.rs` lê `env::args()`, mas o parser `clap` atual rejeita `--bundle` com código `2`.
- `savor queue list --state failed`: a flag `--state` ainda não existe; use `savor-cli --json queue list` e filtre pelo campo de estado externamente.
- `savor doctor` verifica sistema operacional, memória, CPUs, versão e saúde do SQLite, mas **ainda não verifica `ffmpeg` nem `ffprobe`**.

---

## 2. Códigos de saída e ação recomendada

| Código | Significado real | O que fazer |
|---|---|---|
| `0` | Sucesso | Nenhuma ação necessária. |
| `2` | Uso/argumento inválido, config inválida, ou rota/URL não suportada (`UnsupportedUrl`, ex.: perfil, canal, busca, feed, pasta, ao vivo não suportado) | Conferir sintaxe com `--help`, rodar `config validate`, ou usar a URL de um item individual (post, vídeo, foto, pin, trailer) em vez de perfil/canal/lista. |
| `3` | URL sintaticamente inválida em `inspect` ou `formats` | Verificar esquema `https://` e caracteres da URL. |
| `4` | Autenticação necessária: login obrigatório, cookies ausentes, arquivo `--cookies` ilegível/malformado, idade (Steam), senha (Vimeo/Dropbox), Go+ (SoundCloud), só inscritos (Twitch), ou muro de login (Pinterest ~3%) | Conferir o caminho e o formato Netscape de `cookies.txt` (sem colar valores). No Reddit, `--cookies` é obrigatório desta rede. No Pinterest, repetir o comando se cair no muro de ~3%. |
| `5` | Conteúdo bloqueado: DRM (nunca contornado), anti-robô (`TIKTOK_ANTIBOT_CHALLENGE`), IP bloqueado (`TIKTOK_IP_BLOCKED`), verificação de conexão (`VIMEO_CONNECTION_CHECK`) ou bloqueio por país (`SOUNDCLOUD_GEO_BLOCKED`) | Não há contorno no Savor. Confirmar se o conteúdo é acessível legitimamente sem DRM ou restrição geográfica/anti-robô. |
| `6` | Falha de rede, HTTP 429 (rate limit), extração, formato ou transferência (ex.: pedaço que continuou com HTTP 503 depois de todas as tentativas; padrão: 9, `download.retries = 8`) | Conferir conexão/proxy, aguardar o limite de taxa (429). Se o CDN continuar recusando pedaços, repetir com `--concurrency 1`. Conferir `extractor health` e `docs/provas/<site>.md`. |
| `7` | Falha de integridade (`db check` ou `db status` reprovado, ou falha BLAKE3) | Ir para a seção **Corrupção** deste runbook. |
| `8` | Falha de pós-processamento (`ffmpeg`/`ffprobe`) | Ir para a seção **FFmpeg** deste runbook. |
| `9` | Falha de storage / SQLite / escrita em disco | Conferir espaço em disco, permissões da pasta de saída e caminho de `storage.url`. Ir para **Banco ocupado**. |
| `10` | Operação cancelada | Reenviar download se desejado. |
| `70` | Erro interno ou de plugin (inclui falha ao abrir o banco em `doctor`/`queue`) | Conferir `config paths` e permissões do diretório de dados SQLite. |

---

## 3. Job travado

### Comandos que funcionam hoje

```text
savor queue list
savor queue show <JOB_ID>
savor queue pause <JOB_ID>
savor queue resume <JOB_ID>
savor queue retry <JOB_ID>
savor queue cancel <JOB_ID>
```

### Procedimento operacional

1. Listar os jobs (`savor queue list` ou `savor-cli --json queue list`) e inspecionar o ID (`savor queue show <JOB_ID>`).
2. Verificar manualmente no sistema operacional:
   - espaço livre em disco no destino e no diretório do banco SQLite;
   - se há processo `ffmpeg` preso aguardando término;
   - se o link de mídia expirou (em sites com URL assinada temporária, reexecutar `download` do zero em vez de depender de URL antiga).
3. Se o job falhou ou travou, tentar `savor queue retry <JOB_ID>` antes de cancelar (`savor queue cancel <JOB_ID>`).
4. **Pasta `.savor-staging` na saída:** desde 03/12/2026, o job concluído apaga a sua `<saída>/.savor-staging/job_<id>/` (e a `.savor-staging`, se ficar vazia). O que sobra é de job que falhou, foi pausado ou cancelado: o parcial do download direto fica lá de propósito, para `savor queue retry <JOB_ID>` continuar de onde parou (com `Range`, se o arquivo no servidor não mudou). Sobras de versões antigas podem ser apagadas à mão, **sem nenhum download rodando** nessa pasta.

O que **ainda não existe**:

- Comando `savor queue restart` ainda não existe.
- Inspeção de leases e checkpoints pela CLI ainda não existe. A limpeza de `.savor-staging` é automática só para job concluído.

---

## 4. Banco ocupado

O banco SQLite padrão é configurado por `storage.url` (padrão `sqlite://~/.local/share/savor/savor.db`, sobrescrevível via `SAVOR_STORAGE_URL`). Na abertura, o Savor aplica:

- `PRAGMA journal_mode = WAL;`
- `PRAGMA busy_timeout = 5000;`
- `PRAGMA foreign_keys = ON;`
- `PRAGMA synchronous = NORMAL;`

### O que fazer quando houver erro de lock / banco ocupado (código `9` ou `70`)

1. **Confirmar processo único:** garantir que não há outra instância de `savor-cli` ou `savor-daemon` usando o mesmo arquivo `.db` (o daemon grava `daemon.lock` e `daemon.pid` no mesmo diretório do banco).
2. **Confirmar filesystem local:** não armazenar o SQLite (`.db`, `-wal`, `-shm`) em compartilhamentos de rede (SMB/NFS). Use disco local.
3. **Verificar caminho ativo:** rodar `savor config paths` para confirmar qual `DB Storage URL` está em uso.
4. **Nota sobre o daemon:** o subcomando `savor daemon start|stop|status` na CLI ainda não controla serviço (retorna código `2`). Para iniciar o daemon manualmente use `savor-daemon` (ex.: `savor-daemon --help`) e, para encerrá-lo, interrompa o processo `savor-daemon` pelo sistema operacional antes de operar o banco.

---

## 5. Corrupção

Se `savor db check` ou `savor db status` falhar (código `7`):

1. **Parar todas as instâncias** de `savor-cli` e `savor-daemon` que acessem o banco.
2. **Não apagar** o diretório `.savor-staging` nem os arquivos `-wal` / `-shm` antes do diagnóstico.
3. **Fazer backup consistente** antes de qualquer intervenção:
   ```text
   savor db backup <caminho-fora-do-repo>/savor-backup.db
   ```
4. **Verificar integridade:**
   ```text
   savor db check
   ```
5. Se o banco passar em `db check` e precisar compactação após limpeza:
   ```text
   savor db vacuum
   ```

O que **ainda não existe**:

- Comando CLI para reconciliar automaticamente `.savor-staging` com a tabela `archive`.
- Política definitiva de migração/congelamento de schema v1 (pendente na sessão `S0195`).

---

## 6. Cookies (formato Netscape `cookies.txt`)

### Regras de segurança obrigatórias

- **Nunca cole valores de cookies** em chats, logs, issues, testes ou arquivos dentro do repositório.
- Salve o arquivo `cookies.txt` em pasta privada **fora** de qualquer repositório Git, com permissões restritas ao usuário atual.

### Como exportar no formato Netscape

1. Use uma extensão ou exportador confiável do navegador que gere o formato **Netscape HTTP Cookie File** (`# Netscape HTTP Cookie File`, 7 colunas separadas por `TAB`, mantendo linhas `#HttpOnly_`).
2. Salve o arquivo fora da pasta do projeto.

### Como validar e usar hoje

- Validar sintaxe localmente (sem enviar à rede e sem imprimir valores):
  ```text
  savor auth import <caminho/cookies.txt>
  ```
- Usar em um download (passando o caminho do arquivo):
  ```text
  savor download <URL> --cookies <caminho/cookies.txt> -o <pasta-de-saida>
  ```
- Ou configurar via variável de ambiente `SAVOR_COOKIES_FILE=<caminho/cookies.txt>` (ou `network.cookies_file` no TOML).
- **Sessão vencida ou rejeitada:** quando um extrator detecta cookie rejeitado em conteúdo que pode abrir sem login, exibe `Aviso: ...` (`cookies_expired_warning`) e tenta **uma vez** sem login; se o conteúdo exigir conta, falha com código `4`.

O que **ainda não existe** na CLI de autenticação:

- `--auth-profile <nome>` ainda não existe em `download`.
- `savor auth import` hoje apenas valida o arquivo e informa quantos cookies foram lidos; ele **não salva** um perfil gerenciado em disco.
- `savor auth test` é apenas um stub local e ainda não testa cookies contra um site real.

---

## 7. FFmpeg e ffprobe

O `savor doctor` **ainda não verifica** `ffmpeg` nem `ffprobe`. Verifique diretamente no terminal se ambos estão acessíveis no `PATH`:

```text
ffmpeg -version
ffprobe -version
```

- `ffmpeg` e `ffprobe` são obrigatórios sempre que houver merge de vídeo e áudio separados (por exemplo: YouTube HD/4K, Instagram Reels DASH, Facebook DASH, Reddit DASH, Vimeo HLS e Steam HLS).
- Desde 03/12/2026, o baixador DASH também junta vídeo e áudio com o `ffmpeg`; sem ele, um DASH com as duas faixas falha com `DASH_MERGE_UNAVAILABLE`.
- Sem `ffmpeg`/`ffprobe` no `PATH`, operações de merge falham com erro de pós-processamento (código `8` / `MediaError::BackendNotFound`).

---

## 8. Problemas conhecidos em sites específicos

- **Steam (HTTP 503 em galeria) — corrigido em 03/12/2026:** páginas com vários trailers (ex.: `https://store.steampowered.com/app/105600/`) baixam com a concorrência padrão de `4` downloads simultâneos. Quando o CDN da Steam responde HTTP 503 (ou outro status transitório) num pedaço, o baixador repete até `download.retries` vezes (padrão 8), com espera crescente e respeitando `Retry-After` até 60 s. Se ainda assim terminar com `HLS_SEGMENT_FETCH_FAILED` "depois de 9 tentativas" (código `6`), o CDN está recusando por mais tempo: espere alguns minutos ou reduza com `--concurrency 1`:
  ```text
  savor download https://store.steampowered.com/app/105600/ -o <pasta-de-saida>
  ```
- **Reddit (código `4` anônimo):** o Reddit recusa acesso anônimo nesta rede; use `--cookies <caminho/cookies.txt>` de uma conta do Reddit. O Savor repete o primeiro pedido de cada conexão (decisão do dono; pode parar de funcionar se o site mudar).
- **Pinterest (código `4` em ~3% dos pedidos):** o site exibe muro de login aleatório para visitantes sem repetição automática; tente novamente o mesmo comando.
- **Bloqueios código `5`:** DRM, desafio anti-robô do TikTok, verificação de conexão do Vimeo e bloqueio geográfico do SoundCloud são recusados sem contorno.

---

## 9. Rollback

Esta versão não oferece reversão automática do esquema SQLite.

Para rollback manual de um ambiente de desenvolvimento/teste local:

1. Encerrar processos `savor-cli` e `savor-daemon`.
2. Reverter o binário ou commit Git para a revisão anterior validada e recompilar (`cargo build --locked -p savor-cli -p savor-daemon`).
3. Restaurar o arquivo SQLite a partir do backup criado com `savor db backup` e o arquivo de configuração (`savor config paths` indica o caminho).
4. Conferir antes de retomar o uso:
   ```text
   savor config validate
   savor db check
   ```
