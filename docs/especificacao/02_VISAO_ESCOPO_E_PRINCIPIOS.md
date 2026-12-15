# Visão, Escopo e Princípios

## Visão

Fornecer um motor único, previsível e auditável para downloads de mídia, utilizável por pessoas, scripts e outros sistemas, sem vínculo técnico com ferramentas externas de download.

## Escopo funcional

- URL direta de arquivo.
- páginas com um item, múltiplos itens, galerias, playlists, canais e perfis.
- vídeo, áudio, imagem, animação, thumbnail, legenda, capítulos e metadados.
- lives quando tecnicamente disponíveis sem quebra de proteção.
- HTTP/HTTPS, HLS e DASH.
- retries, backoff, proxies, limites, concorrência e retomada.
- cookies Netscape opcionais.
- templates de caminho e nomes.
- deduplicação, integridade e histórico.
- biblioteca, CLI, daemon e API HTTP.

## Não objetivos da primeira versão

- interface gráfica.
- navegador headless de uso geral. Somente o [OneDrive pessoal](../extractors/onedrive-publico.md) pode abrir um navegador real em sessão temporária e sem conta para acessar o download público oficial.
- login por usuário/senha, OAuth ou importação direta de perfil de navegador.
- bypass de DRM, paywall, CAPTCHA ou controle de acesso.
- transcodificação automática sem solicitação.
- cluster distribuído.
- PostgreSQL em produção inicial.
- execução de plugins nativos não isolados.

## Princípios

- **Independência:** nenhuma chamada a yt-dlp/gallery-dl.
- **Contratos antes de sites:** extractor SDK estável antes de escala.
- **Persistência antes de concorrência:** estado correto vale mais que velocidade aparente.
- **Qualidade preservada:** remux preferível a transcode.
- **Segurança por isolamento:** JS e plugins sem capacidades implícitas.
- **Operação explícita:** defaults seguros, toda mudança destrutiva exige opção.
- **Portabilidade:** paths, sinais e processos tratados por adaptadores de plataforma.
- **Observabilidade sem vazamento:** diagnóstico suficiente, segredos redigidos.

## Personas

- usuário de CLI.
- automação local.
- aplicação Rust consumidora.
- servidor doméstico/NAS.
- mantenedor de extractor.
- operador do daemon.
