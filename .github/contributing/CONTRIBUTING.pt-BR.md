# Como contribuir

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · [English](CONTRIBUTING.en.md) · [Español](CONTRIBUTING.es.md) · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · **Português (Brasil)**

Obrigado pelo interesse no Argus. Leia este guia antes de abrir uma issue ou um pull request.

## Relatar problemas

- Os modelos de issue cobrem relatos de bugs, leituras anômalas, suporte a hardware, sugestões de recursos e problemas de tradução; para dúvidas de uso, utilize as [Discussões](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Cada issue deve tratar de apenas um problema ou solicitação.
- Antes de sugerir um recurso, consulte as [solicitações não planejadas](../../docs/not-planned.md) (em chinês).
- Relatos de bugs e leituras anômalas exigem informações de diagnóstico: na página **Sobre**, clique em **Copiar informações de diagnóstico** e cole o resultado (versão, estado de execução, hardware e configurações de exibição). Se o Argus não iniciar, informe a versão completa do Argus, a versão do Windows e o método de instalação.
- Relatos de bugs e leituras anômalas devem anexar logs de diagnóstico; issues sem logs serão fechadas diretamente. Os logs ficam em **Sobre → Abrir pasta de logs**. Se o Argus não iniciar, digite `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` na barra de endereço do Explorador de Arquivos. Anexe os logs correspondentes ao horário do ocorrido e informe a data, a hora e o fuso horário. Em caso de congelamento do sistema ou tela azul (BSOD), use registros já existentes em vez de reproduzir a falha apenas para preencher o formulário.
- Quando o Argus informar que um hardware ainda não é compatível, use o modelo de suporte a hardware: em **Sobre → Suporte a hardware**, clique em **Ver**, depois em **Copiar relatório** e cole o resultado. Não é preciso anexar logs. O conteúdo do relatório e as próximas etapas estão em [suporte a hardware](../../docs/guide/hardware-support.md) (em chinês). Antes de escrever o código, leia [como adicionar hardware](../../docs/development/hardware-support.md) (em chinês).
- Não divulgue vulnerabilidades de segurança publicamente; relate-as de forma privada conforme a [política de segurança](../SECURITY.md) (em chinês).

## Contribuir com traduções

O Argus atingiu o limite de 15 idiomas integrados à interface. Para contribuir com outro idioma, crie um arquivo `.argusplugin` e compartilhe-o na categoria [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins). O [guia fixado em inglês e chinês](https://github.com/Ray-lea/Argus/discussions/913) explica como publicar e atualizar um plug-in.

Para melhorar uma tradução existente, use o modelo **Translation issue** ou envie um pull request com alterações em `locales/`.

## Pull Requests

- Para alterações maiores (novos recursos, mudanças de arquitetura, novas dependências), consulte primeiro as [solicitações não planejadas](../../docs/not-planned.md) (em chinês) e depois abra uma issue para discutir a abordagem.
- Mantenha cada pull request focado em apenas um assunto.
- Para recursos que exijam privilégios de administrador ou driver de kernel, abra primeiro uma issue explicando a necessidade e os limites de segurança.

> [!IMPORTANT]
> Pull requests que afetam a interface do usuário devem ser verificados minuciosamente e incluir capturas de tela e gravações de tela, especialmente em reformulações amplas. Todo trabalho de interface deve atender aos padrões modernos de UI e manter consistência com o design existente no aplicativo; consulte os [princípios de design](../../docs/design/README.md) (em chinês). Contribuições de design frontend de baixa qualidade não são aceitas, e pull requests que não atenderem a esses requisitos serão fechados diretamente.

### Descrição do PR

- Preencha o [modelo de PR](../pull_request_template.md) com o resumo das alterações, motivação, abordagem, detalhes, impacto e verificação; preencha referências, novos recursos e resumo de otimizações conforme necessário. O texto pode ser escrito em chinês ou inglês; mantenha concisas as alterações simples.
- Para novos recursos, descreva o ponto de entrada, os passos de uso, o estado padrão, o escopo e os resultados, incluindo casos sem dados, ações indisponíveis ou estado já atingido. Ao alterar configurações, formatos de histórico, IPC ou permissões, informe a compatibilidade e o impacto na atualização. Se um PR depender de outros, liste a ordem de mesclagem e forneça um link de comparação para a alteração independente.
- Alterações de UI devem incluir capturas de tela do aplicativo em execução após a mudança (layout, estilo, textos, interação e correções visuais). Comparações antes/depois são recomendadas para ajustes em interfaces existentes; mudanças de interação, animação, rolagem ou reformulações amplas também devem incluir gravação de tela ou sequência de quadros. Envie ou incorpore as imagens no corpo do PR e informe o estado da página, idioma, tema, tamanho da janela e escala; indique caso sejam usados dados simulados. Capture apenas a janela ou região relevante; consulte [capturas de tela e gravação](../../docs/development/gpui/verification.md#截图与录制) (em chinês).
- O registro de verificação deve incluir o commit ou a versão compilada, o ambiente, a origem dos dados, os passos ou comandos, os resultados esperados e obtidos, além dos cenários não cobertos e seus motivos. Para falhas já existentes em `main`, inclua o commit de referência e o resultado comparativo no mesmo ambiente com o mesmo comando. Atualize a descrição, as capturas e os resultados de verificação caso commits posteriores alterem o comportamento.

### Ambiente de desenvolvimento

Consulte o [guia de desenvolvimento](../../docs/development/README.md) (em chinês) para pré-requisitos, comandos comuns e métodos de verificação, e a [arquitetura](../../docs/architecture/README.md) (em chinês) para a estrutura do código.

### Verificações antes do envio

- Execute a verificação local correspondente ao escopo das alterações: escreva a documentação seguindo o [guia de estilo de documentação](../../docs/development/docs-style.md) (em chinês), execute `pnpm docs:lint` e revise o diff e os fatos; revise comentários quanto à precisão; valide o formato das traduções e execute `pnpm i18n`; execute os testes e verificações de compilação relevantes para mudanças em Rust e scripts; verifique a renderização e interação reais para mudanças de UI.
- Antes de um lançamento oficial, ou em alterações amplas (interfaces públicas, formatos de dados, dependências, cadeia de compilação) difíceis de cobrir apenas localmente, execute o conjunto completo `start.bat check`: Biome, verificação de documentação, verificação de traduções, verificação de código gerado, testes de scripts, rustfmt, Clippy (`-D warnings`) e testes Rust. O GitHub Actions em PRs continua executando o conjunto completo, além de verificar mensagens de commit, vulnerabilidades em dependências e avisos de licenças de terceiros.
- Para alterações que afetam o custo contínuo (amostragem, renderização, animações, cache ou agendamento), forneça medições comparativas e condições conforme o [guia de linha de base e medição de desempenho](../../docs/development/performance.md) (em chinês); para alterações estáticas de layout e textos, verifique as telas afetadas. Engasgos e regressões de desempenho são tratados como bugs.
- Quando o comportamento mudar (atalhos, configurações, valores padrão, responsabilidades de módulos), atualize a documentação correspondente e as demonstrações afetadas no site. Após alterar dependências, execute `node scripts/notices.mjs` e faça commit do arquivo `THIRD-PARTY-NOTICES.txt` atualizado.

### Mensagens de commit

Tanto as mensagens de commit quanto os títulos de pull request devem seguir o [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) no formato `<type>(<scope>): <descrição>`. A verificação ocorre automaticamente nos PRs; localmente, execute:

```bash
pnpm commitlint origin/main..HEAD
```

Consulte [commits e lançamentos](../../docs/development/release.md#提交信息) (em chinês) para tipos, escopos e exemplos válidos.

### Convenções de código

- Os textos da interface usam chinês escrito formal; sincronize textos adicionados ou alterados em todos os idiomas suportados e siga o [guia de internacionalização e glossário](../../docs/development/i18n.md) (em chinês). Comentários de código devem ser escritos em inglês.
- A camada de coleta utiliza apenas APIs nativas de NT e Win32, sem introduzir WMI, e deve funcionar com privilégios de usuário padrão.
- Arquivos de texto usam quebras de linha LF; arquivos `.bat` usam CRLF.

## Contribuições assistidas por IA

Issues e pull requests elaborados com assistência de IA devem informar isso no corpo do texto e especificar exatamente o nome e a versão do modelo utilizado. Seja na redação do texto, do código ou da documentação, informe o nome concreto do modelo e sua versão, em vez de escrever apenas "IA" ou o nome de uma ferramenta.

Issues geradas exclusivamente por IA, sem contexto, revisão humana ou descrição clara da situação concreta, serão fechadas diretamente.

## Licença

As contribuições enviadas a este repositório são licenciadas sob a mesma [GNU Affero General Public License v3.0 ou posterior](../../LICENSE) (`AGPL-3.0-or-later`) do projeto.
