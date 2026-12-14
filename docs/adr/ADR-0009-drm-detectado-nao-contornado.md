# ADR-0009: DRM detectado, não contornado

Status: Aceita
Data: 2026-07-21

## Contexto

Múltiplos fluxos de vídeo na web são protegidos por esquemas de DRM (Digital Rights Management) como Widevine, FairPlay ou PlayReady, utilizando criptografia EME/CDM. A remoção de proteção contra cópia ou a quebra de esquemas de DRM é ilegal em diversas jurisdições e viola os princípios do projeto Savor.

## Opções

- **Implementar / integrar rotinas de quebra de DRM ou extração de chaves CDM**: Expõe o projeto e contribuidores a riscos legais graves (DMCA takedowns, ações judiciais) e violação de princípios éticos.
- **Ignorar DRM e falhar com erro genérico de rede/parse**: Causa frustração ao usuário sem fornecer diagnósticos claros do motivo da falha.
- **Detecção transparente e explícita de DRM com erro estruturado `DrmProtectedContent`**: Identificar manifests criptografados (ex: `pssh`, `widevine`, `playready`) e interromper a operation informando claramente a presença de DRM sem tentar o contorno.

## Decisão

Manter uma política estrita de **detecção transparente de DRM sem qualquer tentativa de contorno ou decodificação de chaves**. O Savor identificará a proteção e retornará o erro categorizado `SavorError::DrmProtectedContent`.

## Consequências positivas

- Conformidade legal total e proteção do projeto contra takedowns jurídicos.
- Transparência imediata para o usuário final sobre a impossibilidade de download de conteúdo protegido.
- Código limpo e focado em fluxos legítimos e não criptografados por DRM.

## Consequências negativas

- Vídeos protegidos por esquemas proprietários de DRM não poderão ser baixados pelo motor.

## Plano de migração

Tratamento de erros e detecção de DRM integrados ao `savor-core` na Fase 2 (S0008) e Fase 3.
