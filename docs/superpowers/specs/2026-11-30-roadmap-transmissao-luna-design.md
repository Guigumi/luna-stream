# Revisão do Roadmap — transmissão Luna como próximo marco

## 1. Objetivo

Reorientar o roadmap do `luna-stream` para o produto que está sendo construído:
um aplicativo desktop nativo em Rust para gravar, salvar clipes e transmitir a
tela. A transmissão ao vivo passa a ser o próximo marco, com o ecossistema Luna
como primeiro destino integrado.

O `luna-stream` é público e livre para ser copiado e adaptado. O Luna-Project é
privado e pode mudar seu backend para integrar com o aplicativo, sem exigir que
o código público armazene segredos ou dependa da implementação privada.

## 2. Decisões de produto confirmadas

| Tema | Decisão |
|---|---|
| Aplicativo principal | `luna-stream`, aplicativo Rust nativo em desenvolvimento; não depende do Electron legado. |
| Destino prioritário | Salas LiveKit do ecossistema Luna em `lunagg.com.br`. |
| Fluxo visível | Preservar o visual do site e o fluxo atual do bot para criar e entrar em salas. |
| Integração backend | Pode ser redesenhada no Luna-Project para atender o app Rust e manter as regras de autorização no servidor. |
| Repositório público | Deve continuar copiável e adaptável por forks; nunca conter credenciais ou segredos do Luna-Project. |
| Outros destinos | A arquitetura não deve impedir forks ou destinos futuros, mas vários provedores não são requisito do primeiro marco. |
| Assistir à transmissão | O site existente continua sendo a experiência de visualização; um viewer nativo não bloqueia a transmissão. |
| Áudio publicado | A transmissão segue o princípio atual de publicar o áudio do jogo, separando-o de call e microfone. |
| Captura e encode | Transmissão, gravação e replay devem compartilhar a mesma captura e o mesmo encode sempre que tecnicamente possível. |
| Segurança de mídia | E2EE compatível com os requisitos das salas é critério para a decisão técnica do transporte. |

## 3. Direção arquitetural

O fluxo completo cruza o aplicativo público, o backend privado, o bot e o
LiveKit. O bot continua iniciando o fluxo visível atual de criação da sala; o
backend continua sendo a autoridade sobre identidade, associação e permissões.
O app Rust recebe autorização de curta duração por um contrato de desktop
definido em conjunto, publica mídia para a sala e encerra ou atualiza sua
presença conforme o ciclo da transmissão.

Os endpoints existentes do Luna-Project são referência do comportamento atual,
não uma obrigação de compatibilidade. A integração poderá introduzir ou
substituir endpoints, desde que preserve a experiência visual do site e o fluxo
do bot. O contrato público do app não pode depender de segredos compartilhados
nem expor chaves LiveKit de servidor.

O núcleo de captura, encode e distribuição de pacotes permanece separado da
integração de destino. A primeira implementação concreta será Luna; a abstração
deve permitir adaptação por forks sem transformar o primeiro marco num projeto
de suporte a muitos provedores.

## 4. Marcos propostos

### M5 — Transmissão nativa para salas Luna

Substitui os antigos marcos de integração com Electron e de transmissão nativa
separados. O app Rust torna-se o produtor de mídia usado pelo ecossistema Luna.

Escopo:

- Decidir no ADR-0002 o transporte e a implementação LiveKit, com E2EE compatível
  como requisito.
- Definir e implementar o contrato de autenticação e emissão de credencial
  temporária entre o app e o backend privado.
- Integrar o app ao fluxo de sala já iniciado pelo bot, mantendo o backend como
  autoridade para autenticação, autorização e associação à sala.
- Publicar vídeo e áudio do jogo na sala e manter compatibilidade com o viewer
  existente do site.
- Compartilhar captura e encode com gravação e replay, evitando uma segunda
  sessão de captura.

Critérios de saída:

1. Um usuário autorizado cria/seleciona a sala pelo fluxo atual do bot e inicia
   a transmissão pelo app Rust.
2. Participantes autorizados assistem pelo site sem mudança visual.
3. O app não contém segredos privados nem credenciais LiveKit de longa duração.
4. Replay e gravação podem coexistir com a transmissão sem abrir uma segunda
   captura/encode.
5. Falhas de autenticação, permissão, conexão ou publicação são apresentadas ao
   usuário e não deixam a sala em estado falso de transmissão ativa.
6. E2EE funciona quando exigido pela sala, conforme a decisão do ADR-0002.

### M6 — Robustez da transmissão e adaptação por forks

Depois do fluxo Luna funcional, consolidar recuperação e encerramento:

- reconectar ou reportar claramente perda de conexão;
- manter presença e ciclo de vida da sala coerentes com o estado real do app;
- encerrar publicação e credenciais/sessão de forma segura;
- documentar os pontos públicos que um fork pode substituir para autenticação e
  publicação em outro serviço.

Não exige implementar vários provedores upstream sem destinos concretos e
priorizados.

### M7 — Viewer nativo sob demanda (opcional)

O viewer nativo deixa de ser requisito para lançar transmissão Luna, porque o
site já oferece visualização. Pode ser retomado se houver necessidade de assistir
a transmissões sem usar o site ou se outro destino exigir essa experiência.

### M8 — Gate Linux

Mantém a matriz de ambientes/hardware, soak test, reconexão e empacotamento como
gate de qualidade após a transmissão e sua robustez terem sido validadas em
hardware real.

### M9 — Windows

Permanece após o Gate Linux, com captura, áudio, encode e empacotamento nativos
para Windows.

## 5. Alterações documentais previstas

Ao aplicar esta decisão ao roadmap:

- substituir a visão de “Electron hoje, nativa amanhã” pela de `luna-stream`
  como aplicativo principal;
- atualizar diagrama e princípios para representar a transmissão para salas
  Luna como destino prioritário, sem torná-la dependência obrigatória de forks;
- remover M5 como integração com o Electron e consolidar a transmissão Luna no
  M5;
- reposicionar robustez/adaptação como M6 e o viewer nativo como opcional;
- atualizar o ADR-0002 para ser decidido antes da implementação do M5;
- atualizar `docs/plans/README.md` para refletir os marcos novos e não listar a
  integração Electron como trabalho futuro.

Esta especificação não altera código nem o backend privado. A alteração do
roadmap só deve ocorrer após a revisão e aprovação desta especificação.

> **Status:** aprovada pelo usuário em 2026-11-30 e aplicada ao `ROADMAP.md`,
> `README.md`, `docs/plans/README.md` e `docs/adr/README.md`.

## 6. Fora de escopo

- Implementar agora o transporte LiveKit, autenticação ou endpoints do site.
- Alterar o fluxo visível do bot ou o visual do site.
- Implementar suporte upstream a vários serviços de streaming.
- Decidir o ADR-0002 dentro desta revisão documental.
- Remover da história documentos antigos que registram decisões já executadas;
  referências históricas ao Electron devem ser corrigidas somente quando
  apresentarem o Electron como plano futuro ou arquitetura atual.
