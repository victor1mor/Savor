# OneDrive pessoal — compartilhamento público

O extrator `onedrive_publico` busca o arquivo original de um compartilhamento
público individual com download permitido. Consulte os [resultados dos testes
ao vivo](../provas/onedrive_publico.md) para saber quais formatos foram verificados.

## URLs Suportadas

O link HTTPS deve ter o domínio exato
`1drv.ms`, a rota `/i/c/`, `/v/c/` ou `/u/c/` e os dois identificadores
de um compartilhamento pessoal. Use o link curto sem fragmento.
Documentos, pastas, links empresariais e endereços do visualizador ficam de fora.

| Conteúdo | Tipo | Formato |
| --- | --- | --- |
| Imagem | `MediaKind::Image` | JPEG ou PNG |
| Vídeo | `MediaKind::Video` | MP4 |

## Instalação opcional para o OneDrive

Se o visualizador recusar o pedido direto, o Savor precisa de **Python 3.11
ou superior**, **Playwright para Python** e **Edge, Chrome ou Chromium**.
Esses componentes ficam fora do pacote do Savor.
Os outros sites não precisam deles.
O navegador fica desativado quando há proxy ou filtros de rede personalizados
na configuração do Savor, pois ele não aplica essas regras.

Deixe o Python no `PATH`. Se usar um ambiente virtual, ative-o antes de
instalar o Playwright e mantenha-o ativo ao executar o Savor.

### Windows

No PowerShell, instale o Playwright.

```powershell
python -m pip install playwright
```

Se não tiver Edge nem Chrome, instale também o Chromium.

```powershell
python -m playwright install chromium
```

### Linux e macOS

Recomendamos instalar o Playwright em um ambiente virtual.

```sh
python3 -m venv .venv
source .venv/bin/activate
python3 -m pip install playwright
```

Se não tiver Edge nem Chrome, instale também o Chromium.

```sh
python3 -m playwright install chromium
```

O Savor procura primeiro o Edge, depois o Chrome e por último o Chromium
instalado pelo Playwright. O ambiente testado usou Windows, Edge e Playwright
1.58.0. Consulte a [documentação de navegadores do Playwright](https://playwright.dev/python/docs/browsers)
para os requisitos de cada sistema.

## Resolução

### Pedido direto

O pedido usa acesso anônimo (`AnonymousAuth`) e a identificação `Savor/1.0`.
Não usa sessão Netscape, chave de aplicativo nem execução via QuickJS.
O extrator solicita os 16 primeiros bytes com a opção de download, preserva os demais
parâmetros do link e descarta o fragmento.

Para aceitar o arquivo como candidato, o extrator exige uma resposta parcial com
o tamanho total, um anexo, tipo de mídia e assinatura compatíveis.
O destino HTTPS precisa ser a rota de download de `onedrive.live.com`
ou um subdomínio de `files.1drv.com`. A resposta final de uma página
HTML não é um arquivo de mídia.

### Visualizador oficial

Somente o OneDrive pode acionar o navegador. Isso ocorre quando a página
inicial de `onedrive.live.com` responde HTTP 403 com indicação de bloqueio
do pedido. Um 403 genérico, uma exigência de login, uma recusa de permissão
ou a indicação de DRM encerram a tentativa.

O núcleo inicia o Playwright em um subprocesso com uma sessão descartável
do navegador. O Savor não importa o perfil pessoal, não entra em conta,
não copia cabeçalhos do navegador e não chama uma API privada diretamente.

1. Na consulta, o Savor verifica se o botão **Baixar** está disponível e lê
   o tipo e o tamanho em bytes informados pelo visualizador. A consulta tem
   limite de 90 segundos e não aciona o botão.
2. Na transferência, uma nova sessão abre o mesmo compartilhamento e aciona
   o botão oficial. O limite do subprocesso é de uma hora. Uma transferência
   interrompida pelo navegador precisa recomeçar do zero.
3. Antes de publicar o arquivo na pasta de saída, o Savor confere o tamanho
   exato e a assinatura dos primeiros 16 bytes com o formato planejado.
   O Savor recusa divergências e não converte a mídia.

O botão precisa estar habilitado. Caso o compartilhamento seja removido
ou o visualizador deixe de informar o tamanho e o tipo, o download pode falhar.

O extrator não atribui dimensões que a fonte não informou.
O plano do navegador guarda o link curto do compartilhamento, sem persistir
o endereço temporário do servidor de mídia. A `CanonicalUrl` identifica
o compartilhamento. O identificador interno usa um resumo do caminho.
As saídas de diagnóstico ocultam o caminho e os parâmetros do link.

## Erros

| Condição | Resultado | Saída |
| --- | --- | --- |
| Rota incompatível | `ExtractError::UnsupportedUrl` | 2 |
| Falta de um componente do navegador | `ONEDRIVE_BROWSER_UNAVAILABLE` | 2 |
| Login, HTTP 401 ou permissão explicitamente negada | Autorização necessária | 4 |
| DRM | Recusa sem contorno | 5 |
| HTTP 404 ou 410 | Arquivo ausente | 6 |
| HTTP 403 sem causa declarada | Solicitação recusada | 6 |
| HTTP 429 | Limite de pedidos, com `Retry-After` quando válido | 6 |
| HTTP 5xx | Falha no servidor | 6 |

## Testes e Critérios de Aceite

Em `fixtures/extractors/onedrive_publico/`, os erros 401 e 404 preservam
somente o campo de erro de respostas reais da API do OneDrive pessoal.
Os testes sem rede simulam respostas de arquivo e DRM. Também verificam
quais recusas podem acionar o navegador e rejeitam arquivos com assinatura
ou tamanho incompatível.

A promoção a estável exige que o Savor baixe a mídia por um link público,
sem conta. É preciso conferir o SHA-256 de todos os bytes com o original
e repetir o download no teste ao vivo. A resposta a um pedido parcial,
por si só, não comprova que a mídia pode ser baixada.
