# Deezer (S0396)

Medições em 02/12/2026, com User-Agent Savor/1.0, sem conta e sem cookies.

| Pedido | Resultado |
|---|---|
| GET da faixa `https://www.deezer.com/en/track/3135556` | HTTP 200, 33.208 bytes de HTML |
| GET `https://api.deezer.com/track/3135556` | HTTP 200, 4.900 bytes de JSON. Duração de 226 s e campo `preview` preenchido. Nenhuma URL pública do áudio completo foi encontrada nessa resposta. |
| GET com `Range: bytes=0-0` em `https://link.deezer.com/s/34zCi0S9epZZBaagDVgee` | Três redirecionamentos até `www.deezer.com/br/track/126424015`, HTTP 206 |
| GET com `Range: bytes=0-0` em `https://deezer.page.link/mQ3iea4WLFcELC6EA` | Dois redirecionamentos até `www.deezer.com/br/album/329340537`, HTTP 200 |

A existência de uma prévia na resposta pública indica uma oferta separada. A evidência de DRM vem da própria Deezer, que declara usar ferramentas de gestão de direitos e criptografia para proteger o conteúdo musical do serviço. A declaração pública retornou HTTP 200 na medição. [Declaração da Deezer publicada pelo GitHub](https://github.com/github/dmca/blob/master/2021/02/2021-02-10-deezer.md)

Prévia de 30 s: não implementada, aguarda decisão.

## Recusa pela CLI

~~~powershell
$d = Join-Path $env:TEMP 'savor-audio-probes'
$env:SAVOR_STORAGE_URL = Join-Path $d 'deezer.db'
./target/debug/savor-cli.exe download https://www.deezer.com/en/track/3135556
./target/debug/savor-cli.exe download https://link.deezer.com/s/34zCi0S9epZZBaagDVgee
./target/debug/savor-cli.exe download https://deezer.page.link/mQ3iea4WLFcELC6EA
~~~

Os três comandos retornaram código 5 e a mesma mensagem.

~~~text
Erro: [EXTRACT_DRM_PROTECTED] (DRM) O Deezer protege o catálogo com DRM. O Savor recusa o download e não contorna DRM.
~~~

## Portões

O fmt e o Clippy passaram. A suíte do workspace teve 1069 testes aprovados e 96 ignorados. O comando `cargo test --workspace --locked -- --ignored deezer` teve 1 teste(s) aprovado(s).
