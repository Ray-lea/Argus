<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Logotipo do Argus">

# Argus

**Um gerenciador de tarefas para Windows rápido, moderno e rico em informações**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="README.en.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-inactive-dark.svg"><img src="../docs/images/languages/en-inactive-light.svg" alt="English" height="32"></picture></a>
  <a href="README.es.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-inactive-dark.svg"><img src="../docs/images/languages/es-inactive-light.svg" alt="Español" height="32"></picture></a>
  <a href="README.de.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-inactive-dark.svg"><img src="../docs/images/languages/de-inactive-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="README.ja.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-inactive-dark.svg"><img src="../docs/images/languages/ja-inactive-light.svg" alt="日本語" height="32"></picture></a>
  <a href="README.ko.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ko-inactive-dark.svg"><img src="../docs/images/languages/ko-inactive-light.svg" alt="한국어" height="32"></picture></a>
  <br>
  <a href="README.fr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-inactive-dark.svg"><img src="../docs/images/languages/fr-inactive-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-active-dark.svg"><img src="../docs/images/languages/pt-BR-active-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/en/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/pt-BR-dark.svg"><img src="../docs/images/website/pt-BR-light.svg" alt="Site e demonstração"></picture></a>

[![Última versão](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases=&sort=semver&label=%C3%9Altima+vers%C3%A3o&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Downloads](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=Downloads&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Plataforma](https://img.shields.io/static/v1?label=Plataforma&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Licença](https://img.shields.io/static/v1?label=Licen%C3%A7a&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Recursos](#features) · [Comparação](#comparison) · [Download](#download) · [Documentação](#documentation) · [Comunidade](#community)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="Página Processos do Argus, com os aplicativos ordenados por nome e seu uso de recursos. Os gráficos acima exibem o último minuto de atividade de CPU, memória, disco, rede e GPU.">
</picture>

<sub>Prévia da interface em inglês.</sub>

<br>

O Argus consulta diretamente as interfaces nativas do Windows em Rust e constrói sua interface com componentes nativos do GPUI Kit, com gráficos que fluem continuamente na taxa de atualização da tela. O nome vem de Argos Panoptes, o gigante de cem olhos da mitologia grega.

<a id="comparison"></a>

## ⚡ Comparação com o Gerenciador de Tarefas do Windows

| | Argus | Gerenciador de Tarefas do Windows |
| --- | --- | --- |
| Troca de página e ordenação | 28–52 ms | 127–871 ms |
| Inicialização a frio | 739 ms | 2970 ms |
| Histórico de uso de recursos | 30 dias por padrão; mostra os processos mais ativos em qualquer momento passado | Os gráficos de desempenho mostram os últimos 60 segundos |
| Leituras de hardware | Temperatura da CPU (requer os sensores do kernel) e potência, integridade dos discos e atributos SMART | Sem temperatura da CPU nem integridade dos discos |
| Diagnóstico | Arquivos em uso, conexões e portas, alertas de vazamento de recursos | Não disponível; conexões e identificadores de arquivo exigem o Monitor de Recursos |

Os tempos são medianas em um PC ocioso, do clique (na inicialização a frio, da abertura do programa) até a janela exibir por completo a tela de destino. Em um PC ocupado a diferença aumenta: ordenar no Gerenciador de Tarefas do Windows leva 2,5 segundos, enquanto o Argus continua abaixo de 100 ms. A comparação completa e as condições de medição estão em [Comparação com o Gerenciador de Tarefas do Windows](../docs-en/start/comparison.md) (em inglês).

<a id="features"></a>

## ✨ Recursos

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-pt-BR-dark.svg"><img src="../docs/images/features/processes-pt-BR-light.svg" width="390" alt="A página Processos alterna da visualização por aplicativos para a árvore de processos e pesquisa code para filtrar o Visual Studio Code e seus processos filhos"></picture><br><b>Processos</b>: visualização por aplicativos, árvore de processos ou lista, com pesquisa, ordenação e finalização de árvore de processos. Selecione vários processos para finalizá-los ou alterar a prioridade em lote. Programas que parecem vazar identificadores ou processos são marcados.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-pt-BR-dark.svg"><img src="../docs/images/features/performance-pt-BR-light.svg" width="390" alt="A página Desempenho exibe utilização, velocidade, temperatura e potência da CPU, com gráficos individuais para cada núcleo P e E"></picture><br><b>Desempenho</b>: uso por núcleo, frequência, temperatura e potência da CPU, além de memória, discos (com integridade e atributos SMART), rede e GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-pt-BR-dark.svg"><img src="../docs/images/features/history-pt-BR-light.svg" width="390" alt="Na página Histórico, seleciona-se 3 dias no seletor de intervalo e clica-se em dois períodos no gráfico, exibindo abaixo os processos mais ativos de cada momento"></picture><br><b>Histórico</b>: escolha um intervalo de tempo e clique em qualquer ponto do gráfico para ver os processos mais ativos naquele momento</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-pt-BR-dark.svg"><img src="../docs/images/features/files-pt-BR-light.svg" width="390" alt="Ao arrastar uma planilha para a janela, a caixa de diálogo lista o Excel e o Explorador de Arquivos que a estão usando e finaliza um deles"></picture><br><b>Arquivos em uso</b>: arraste um arquivo ou pasta para a janela para listar os processos que o estão usando</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-pt-BR-dark.svg"><img src="../docs/images/features/rules-pt-BR-light.svg" width="390" alt="Clique com o botão direito em HandBrake para definir a prioridade como Baixa e ativar o Modo de eficiência"></picture><br><b>Menu de contexto</b>: defina a prioridade, ative o Modo de eficiência ou adicione regras aplicadas a cada inicialização</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-pt-BR-dark.svg"><img src="../docs/images/features/ports-pt-BR-light.svg" width="390" alt="Uma pesquisa por 8080 na página Conexões encontra o processo escutando na porta e o conectado a ela, e encerra a conexão"></picture><br><b>Conexões e portas</b>: pesquise conexões e seus processos por porta e encerre conexões diretamente</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-pt-BR-dark.svg"><img src="../docs/images/features/ai-pt-BR-light.svg" width="806" alt="Um cliente de IA pergunta por que o computador ficou lento ontem à tarde e responde após chamar duas ferramentas do Argus via MCP; ao lado, a página Histórico do Argus destaca 15:05–15:20 e lista os processos mais ativos desse intervalo"></picture><br><b>Acesso de IA</b>: clientes de IA locais podem consultar processos, desempenho, histórico, serviços e itens de inicialização em modo somente leitura via MCP, desativado por padrão (<a href="../docs-en/guide/settings/ai-access.md">guia</a>, em inglês)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Serviços e inicialização</b><br>Inicie, pare e exclua serviços, altere o tipo de inicialização e ative, desative ou exclua itens de inicialização. A página Inicialização inclui tarefas agendadas que não são do sistema, com filtro por «Local».</td>
<td width="50%" valign="top"><b>Bandeja e monitores</b><br>O ícone da bandeja exibe o uso de CPU em tempo real, e os monitores da área de trabalho e da barra de tarefas mantêm as leituras sempre visíveis; <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> mostra ou oculta a janela</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Substituição do Gerenciador de Tarefas</b><br>Pode <a href="../docs-en/architecture/task-manager.md">substituir o Gerenciador de Tarefas do Windows</a> (documentação em inglês) e abrir com <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>; executa novas tarefas e reinicia o Explorador de Arquivos. Executar nova tarefa oferece cinco identidades em «Executar como».</td>
<td width="50%" valign="top"><b>Aparência e idiomas</b><br>Fundo Mica que acompanha a cor de destaque e o tema claro ou escuro do Windows; 11 idiomas de interface</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Atualizações integradas</b><br>Canais Estável e Beta, download em segundo plano e notas de versão no aplicativo</td>
<td width="50%" valign="top"><b>Permissões e privacidade</b><br>Todos os processos são visíveis com uma conta padrão; o serviço privilegiado e a execução como administrador são opcionais. Sem telemetria de uso nem relatórios automáticos de falhas (<a href="../PRIVACY.md#english">política de privacidade</a>, em inglês)</td>
</tr>
</table>

<details>
<summary><b>Adicionar o Argus a um cliente de IA</b></summary>

Ative **Permitir clientes de IA** no grupo **Acesso de IA** das configurações e adicione o Argus de uma destas maneiras:

- **Pelo cliente de IA**: clique em **Copiar instruções** no cartão **Deixar o cliente de IA configurar** e envie o texto a um cliente de IA capaz de executar comandos ou editar arquivos (como um assistente de programação); o cliente adicionará o Argus à própria configuração MCP.
- **Manualmente**: clique em **Copiar configuração** no cartão **Configuração do cliente** e adicione o trecho ao arquivo de configuração MCP do cliente de IA. Ele segue o formato abaixo, usando o caminho do programa mostrado no cartão.

```json
{
  "mcpServers": {
    "argus": {
      "command": "C:\\Program Files\\Argus\\argus.exe",
      "args": ["--mcp"]
    }
  }
}
```

Os clientes de IA têm acesso somente leitura: não podem finalizar processos nem alterar configurações, e não recebem linhas de comando, títulos de janela, nomes de contas, conexões de rede nem endereços. Um cliente de IA pode enviar os resultados das consultas ao serviço de modelo que utiliza; consulte a política de privacidade dele antes de ativar esta opção. Saiba mais em [Acesso de IA](../docs-en/guide/settings/ai-access.md) (em inglês).

</details>

<sub>Devido às limitações de espaço e formato de imagem de um README, as demonstrações acima são recriações simplificadas da interface do Argus com processos e dados fictícios. Elas servem apenas como referência visual; o aplicativo real prevalece. Explore a interface interativa e o tour de recursos no [site oficial](https://argustask.com/en/) (em inglês) direto no navegador, sem precisar baixar ou instalar.</sub>

<a id="download"></a>

## 📦 Download

A versão mais recente está disponível em [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) ou na [página oficial de downloads](https://argustask.com/en/download/) (em inglês).

As diferenças entre a versão instalada e a versão portátil, a verificação dos downloads e as atualizações estão em [Instalação e atualizações](../docs-en/start/install.md) (em inglês).

<a id="system-requirements"></a>

## 💻 Requisitos do sistema

- **Sistema operacional**: Windows 10 22H2 (compilação 19045) ou posterior, incluindo Windows 11; arquiteturas x64 e ARM64.
- **Gráficos**: adaptador gráfico e driver compatíveis com DirectX 11.

As versões do Windows verificadas, diferenças entre recursos e permissões necessárias estão detalhadas no [guia de compatibilidade](../docs-en/guide/hardware-data.md#system-compatibility) (em inglês).

<a id="keyboard-shortcuts"></a>

## 🔑 Atalhos de teclado

| Ação | Teclas |
| --- | --- |
| Alternar página | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Próxima página / página anterior | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Pesquisar processos | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Pausar atualizações temporariamente | Manter <kbd>Ctrl</kbd> pressionado; soltar para retomar (em Processos e Desempenho) |
| Abrir detalhes | <kbd>Enter</kbd> |
| Finalizar tarefa | <kbd>Alt</kbd>+<kbd>E</kbd> ou <kbd>Delete</kbd>; <kbd>Shift</kbd>+<kbd>Delete</kbd> ignora a confirmação |
| Mostrar ou ocultar a janela (global) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

A lista completa está em **Configurações → Atalhos de teclado → Ver atalhos**. O [guia do usuário](../docs-en/guide/README.md) (em inglês) traz mais detalhes.

<a id="documentation"></a>

## 📚 Documentação

Os guias detalhados estão disponíveis em inglês. A [documentação on-line](https://argustask.com/en/docs/) oferece as edições estável e de desenvolvimento.

| Documento | Conteúdo |
| --- | --- |
| [Primeiros passos](../docs-en/start/quick-start.md) | Início rápido, apresentação do Argus, instalação e atualizações, comparação com o Gerenciador de Tarefas do Windows |
| [Guia do usuário](../docs-en/guide/README.md) | Interface e operações, bandeja e atalhos, configurações, fontes e limites dos dados de hardware |
| [Guia de desenvolvimento](../docs-en/development/README.md) | Ambiente e comandos, compilação e caches, referências e medição de desempenho |
| [Arquitetura](../docs-en/architecture/README.md) | Camadas do sistema, fluxo de dados, tecnologias e responsabilidades dos módulos |
| [Design](../docs-en/design/README.md) | Princípios de design, animação dos gráficos, aparência e materiais da janela |
| [Problemas conhecidos](../docs-en/known-issues.md) | Limitações da versão atual |
| [Registro de alterações](../changelog/pt-BR.md) | Alterações detalhadas de cada versão |

<a id="community"></a>

## 💬 Comunidade

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![Grupo do QQ 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Canal do Telegram @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Perguntas sobre o uso podem ser feitas no [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). O grupo do QQ (em chinês) permite relatar problemas, sugerir recursos e trocar experiências com outros usuários. O canal do Telegram publica avisos de novas versões e novidades do projeto. Ambos também podem ser abertos pelo Argus em **Sobre → Entrar no grupo do QQ** e **Sobre → Entrar no canal**.

<a id="build-from-source"></a>

## 🔧 Compilar a partir do código-fonte

Requisitos:

- Toolchain Rust `stable-x86_64-pc-windows-msvc` ou `stable-aarch64-pc-windows-msvc`, versão 1.100.0 ou posterior.
- Node.js 26.x a partir da 26.13.1, ou 24.x LTS a partir da 24.22.3, e pnpm 12.26.0.
- Visual Studio Build Tools com a carga de trabalho de desenvolvimento para desktop com C++.

Execute no PowerShell na raiz do repositório:

```powershell
.\start.bat           # Desenvolvimento: recompila e reinicia ao alterar Rust ou recursos; se falhar, mantém a instância atual
.\start.bat build     # Compilação de lançamento: gera target\release\argus.exe
```

O [guia de desenvolvimento](../docs-en/development/README.md) (em inglês) explica verificações de código, criação do instalador e limpeza de caches.

<a id="contributing"></a>

## 🤝 Contribuir

Relatos de problemas e pull requests são bem-vindos. Antes de contribuir, consulte o [guia de contribuição](../.github/contributing/CONTRIBUTING.en.md) (em inglês). Vulnerabilidades devem ser relatadas em privado conforme a [política de segurança](../.github/SECURITY.md) (em chinês).

<a id="roadmap"></a>

## 🧭 Roteiro

Consulte o [registro de alterações](../changelog/pt-BR.md) para ver os recursos já lançados e o [roteiro](../docs-en/roadmap.md) (em inglês) para conhecer os planos. Entre os itens planejados estão:

- [ ] **Mais sensores de hardware**: ampliar a cobertura de hardware de consumo por meio do driver oficial PawnIO; consulte o [hardware compatível](../docs-en/guide/hardware-data.md) (em inglês).
- [ ] **Mais combinações de teclas**: diferenciar modificadores esquerdo e direito e oferecer suporte a combinações apenas de modificadores ou de duas teclas comuns.

<a id="code-signing-policy"></a>

## 🔐 Política de assinatura de código

O serviço gratuito de assinatura de código é fornecido pela [SignPath.io](https://about.signpath.io/) e o certificado pela [SignPath Foundation](https://signpath.org/).

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

A assinatura de teste já está integrada. Atualmente, os lançamentos oficiais são distribuídos sem assinaturas Windows Authenticode. Quando a assinatura de produção for ativada, ela abrangerá o aplicativo Argus, os auxiliares do Gerenciador de Tarefas, o desinstalador e o instalador compilados a partir deste repositório via GitHub Actions. Programas de terceiros incluídos mantêm suas assinaturas originais.

- **Responsável pelo código e revisões**: [@Ray-lea](https://github.com/Ray-lea), responsável por manter o código e revisar contribuições externas.
- **Responsável pelas aprovações**: [@Ray-lea](https://github.com/Ray-lea), responsável por aprovar manualmente cada solicitação de assinatura de produção.
- **Política de privacidade**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Descreve a verificação de atualizações ativada por padrão, o uso alternativo de proxies, os downloads sob demanda do PawnIO, comentários voluntários e o tratamento de dados por terceiros.

As atualizações integradas usam uma chave de publicação Minisign independente para verificar os instaladores e seus números de versão. O Windows Authenticode identifica o signatário do executável.

<a id="acknowledgements"></a>

## 🙏 Agradecimentos

O Argus é construído sobre os seguintes projetos de código aberto:

| Projeto | Uso |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Componentes nativos de área de trabalho, janelas, tabelas e gráficos |
| [windows-rs](https://github.com/microsoft/windows-rs) | Bindings Rust para as APIs nativas do Windows |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Verificações de desenvolvimento e empacotamento para Windows |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) e outros crates Rust | Serialização, requisições de rede e recursos básicos |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Driver assinado e módulos de coleta para sensores opcionais do kernel |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Referências de layout de registradores de CPU, como as tabelas AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Interfaces de telemetria de GPU |

A lista completa de componentes de terceiros e seus avisos de licença encontra-se em [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).

Agradecemos à comunidade [LINUX DO](https://linux.do/) pelo apoio.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-pt-BR-dark.svg"><img src="../docs/images/supporters/bronyaicu-pt-BR-light.svg" width="720" alt="Apoio ao projeto &amp; agradecimento especial: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ Histórico de estrelas e reconhecimento

Se o Argus for útil no dia a dia, deixar uma estrela no GitHub é a forma mais direta de apoiar o projeto e ajudar mais pessoas a descobri-lo.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Evolução do número de estrelas do Argus">
  </picture>
</a>

App em destaque na [vitrine oficial do GPUI Kit](https://gpui-kit.com/apps/) e incluído na [edição 422 do Tech Enthusiast Weekly de Ruan Yifeng](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html) (em chinês).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 Licença

O Argus é software livre distribuído sob a [Licença Pública Geral Affero da GNU](../LICENSE), versão 3 ou, à sua escolha, qualquer versão posterior (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · Gerenciador de tarefas para Windows · © 2026 Argus contributors</sub>
</div>
