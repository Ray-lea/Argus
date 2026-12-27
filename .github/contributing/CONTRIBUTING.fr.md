# Guide de contribution

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · [English](CONTRIBUTING.en.md) · [Español](CONTRIBUTING.es.md) · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · **Français** · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

Merci de l’intérêt porté à Argus. Consulter cette page avant d’ouvrir un ticket (issue) ou une pull request.

## Signaler un problème

- Les modèles de ticket couvrent les rapports de bogue, les mesures anormales, la prise en charge du matériel, les suggestions de fonctionnalités et les problèmes de traduction ; pour les questions d’utilisation, utiliser [Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Chaque ticket ne doit porter que sur un seul problème ou une seule demande.
- Avant de suggérer une fonctionnalité, consulter les [demandes non prévues](../../docs/not-planned.md) (en chinois).
- Les rapports de bogue et d’anomalies de mesures nécessitent les informations de diagnostic : dans la page **À propos**, cliquer sur **Copier les informations de diagnostic** puis coller le contenu (version, état d’exécution, matériel et paramètres d’affichage). Si Argus ne démarre pas, indiquer la version complète d’Argus, la version de Windows et le mode d’installation.
- Les rapports de bogue et d’anomalies de mesures doivent impérativement inclure les journaux de diagnostic ; tout ticket sans journal sera fermé directement. Les journaux se trouvent sous **À propos → Ouvrir le dossier des journaux**. Si Argus ne démarre pas, saisir `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` dans la barre d’adresse de l’Explorateur de fichiers. Joindre les journaux couvrant l’incident et préciser l’heure ainsi que le fuseau horaire. En cas de gel complet du système ou d’écran bleu, utiliser les journaux existants sans reproduire le plantage uniquement pour remplir le formulaire.
- Lorsqu’Argus indique qu’un matériel n’est pas encore pris en charge, utiliser le modèle consacré à la prise en charge du matériel : dans **À propos → Prise en charge du matériel**, cliquer sur **Afficher**, puis sur **Copier le rapport** et coller le contenu. Les journaux ne sont pas nécessaires. Le contenu du rapport et la suite du traitement sont décrits dans [prise en charge du matériel](../../docs/guide/hardware-support.md) (en chinois). Avant d’écrire du code, lire [prendre en charge un nouveau matériel](../../docs/development/hardware-support.md) (en chinois).
- Ne pas divulguer publiquement les vulnérabilités de sécurité ; les signaler en privé conformément à la [politique de sécurité](../SECURITY.md) (en chinois).

## Contribuer aux traductions

Argus a atteint la limite de 15 langues intégrées à l’interface. Pour proposer une autre langue, créez un fichier `.argusplugin` et partagez-le dans la catégorie [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins). Le [guide épinglé en anglais et en chinois](https://github.com/Ray-lea/Argus/discussions/913) explique comment publier et mettre à jour une extension.

Pour améliorer une traduction existante, utilisez le modèle **Translation issue** ou soumettez une pull request modifiant les fichiers de `locales/`.

## Pull Requests

- Pour les changements importants (nouvelles fonctionnalités, refonte d’architecture, nouvelles dépendances), consulter d’abord les [demandes non prévues](../../docs/not-planned.md) (en chinois), puis ouvrir un ticket afin de discuter de l’orientation.
- Chaque pull request ne doit traiter qu’un seul sujet.
- Pour les fonctionnalités nécessitant des privilèges d’administrateur ou un pilote noyau, expliquer d’abord la nécessité et les limites de sécurité dans un ticket.

> [!IMPORTANT]
> Les pull requests touchant à l’interface utilisateur doivent être soigneusement vérifiées et accompagnées de captures d’écran et d’enregistrements vidéo, en particulier pour les refontes importantes. Toute conception d’interface doit respecter les standards modernes d’UI et rester cohérente avec le design existant de l’application ; voir les [principes de conception](../../docs/design/README.md) (en chinois). Les contributions de design frontend de qualité insuffisante ne sont pas acceptées et les pull requests ne respectant pas ces exigences seront fermées directement.

### Description de la PR

- Remplir le [modèle de PR](../pull_request_template.md) avec le résumé des changements, la motivation, l’approche, les détails, l’impact et la vérification ; compléter les références, les nouvelles fonctionnalités et le résumé des optimisations si nécessaire. Le texte peut être rédigé en chinois ou en anglais ; rester concis pour les changements simples.
- Pour une nouvelle fonctionnalité, décrire le point d’entrée, les étapes d’utilisation, l’état par défaut, la portée et les résultats attendus, y compris en cas d’absence de données, d’action indisponible ou d’état cible déjà atteint. Si les paramètres, formats d’historique, IPC ou autorisations sont modifiés, préciser la compatibilité et l’impact sur la mise à niveau. En cas de dépendance envers d’autres PR, indiquer l’ordre de fusion et fournir un lien de comparaison pour le diff autonome.
- Les modifications d’UI doivent inclure des captures d’écran de l’application en cours d’exécution après modification (mise en page, style, libellés, interactions et corrections d’affichage). Une comparaison avant/après est recommandée pour l’ajustement d’une interface existante ; les changements d’interaction, d’animation, de défilement ou les refontes importantes doivent également inclure un enregistrement d’écran ou une séquence d’images. Téléverser ou intégrer les images dans le corps de la PR en indiquant l’état de la page, la langue, le thème, la taille de la fenêtre et l’échelle ; préciser si des données simulées sont utilisées. Ne capturer que la fenêtre ou la zone concernée ; voir [captures et enregistrements](../../docs/development/gpui/verification.md#截图与录制) (en chinois).
- Le journal de vérification doit inclure le commit ou la version compilée, l’environnement, la source de données, les étapes ou commandes, les résultats attendus et obtenus, ainsi que les scénarios non couverts et leur raison. En cas d’échec préexistant sur `main`, joindre le commit de référence et le résultat comparatif dans le même environnement avec la même commande. Mettre à jour la description, les captures et la vérification si des commits ultérieurs modifient le comportement.

### Environnement de développement

Les prérequis, commandes courantes et méthodes de vérification figurent dans le [guide de développement](../../docs/development/README.md) (en chinois), et la structure du code dans l’[architecture](../../docs/architecture/README.md) (en chinois).

### Vérifications avant soumission

- Effectuer la vérification locale adaptée à la portée des changements : rédiger la documentation selon le [guide de style de la documentation](../../docs/development/docs-style.md) (en chinois), exécuter `pnpm docs:lint` et vérifier les différences et les faits ; vérifier les commentaires ; contrôler le format des traductions et exécuter `pnpm i18n` ; exécuter les tests pertinents et vérifications de compilation pour Rust et les scripts ; vérifier le rendu et les interactions réels pour les changements d’UI.
- Avant une version officielle, ou pour des changements étendus (interfaces publiques, formats de données, dépendances, chaîne de compilation) difficiles à couvrir localement, exécuter la vérification complète `start.bat check` : Biome, vérification de la documentation, des traductions et du code généré, tests des scripts, rustfmt, Clippy (`-D warnings`) et tests Rust. GitHub Actions exécute toujours la suite complète sur les PR, ainsi que commitlint, l’audit des vulnérabilités des dépendances et les avis de licences tierces.
- Pour les changements affectant le coût continu (échantillonnage, rendu, animations, mise en cache, ordonnancement), fournir des mesures comparatives et leurs conditions conformément au [guide de performance et de mesure](../../docs/development/performance.md) (en chinois) ; pour les ajustements statiques de mise en page ou de texte, vérifier les écrans concernés. Les saccades et régressions de performance sont traitées comme des bogues.
- Lorsque le comportement change (raccourcis, paramètres, valeurs par défaut, responsabilités de modules), mettre à jour la documentation associée et les démonstrations concernées du site web. Après une modification des dépendances, exécuter `node scripts/notices.mjs` et commiter le fichier `THIRD-PARTY-NOTICES.txt` mis à jour.

### Messages de commit

Les messages de commit et les titres de pull request doivent suivre [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) au format `<type>(<scope>): <description>`. Ils sont vérifiés automatiquement sur les PR ; en local, exécuter :

```bash
pnpm commitlint origin/main..HEAD
```

Voir [commits et publications](../../docs/development/release.md#提交信息) (en chinois) pour les types, portées et exemples autorisés.

### Conventions de code

- Les textes d’interface utilisent un chinois écrit soutenu ; synchroniser les chaînes ajoutées ou modifiées dans toutes les langues prises en charge et suivre le [guide d’internationalisation et le glossaire](../../docs/development/i18n.md) (en chinois). Les commentaires de code sont rédigés en anglais.
- La couche de collecte utilise uniquement les API natives NT et Win32, sans WMI, et doit fonctionner avec des privilèges d’utilisateur standard.
- Les fichiers texte utilisent des fins de ligne LF ; les fichiers `.bat` utilisent CRLF.

## Contributions assistées par IA

Les tickets et pull requests rédigés avec l’assistance d’une IA doivent le mentionner dans le corps du texte en indiquant précisément le nom et la version du modèle utilisé. Qu’il s’agisse de rédaction de texte, de code ou de documentation, préciser le nom concret du modèle et son numéro de version plutôt que d’écrire simplement « AI » ou le nom d’un outil.

Les tickets générés uniquement par IA, sans contexte, sans relecture humaine ni description claire de la situation concrète, seront fermés directement.

## Licence

Les contributions soumises à ce dépôt sont placées sous la même licence que le projet : [GNU Affero General Public License version 3 ou ultérieure](../../LICENSE) (`AGPL-3.0-or-later`).
