<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Logo d’Argus">

# Argus

**Un gestionnaire de tâches rapide, moderne et riche en informations pour Windows**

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
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-active-dark.svg"><img src="../docs/images/languages/fr-active-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/fr/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/fr-dark.svg"><img src="../docs/images/website/fr-light.svg" alt="Site web et démo"></picture></a>

[![Dernière version](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases=&sort=semver&label=Derni%C3%A8re+version&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Téléchargements](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=T%C3%A9l%C3%A9chargements&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Plateforme](https://img.shields.io/static/v1?label=Plateforme&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Licence](https://img.shields.io/static/v1?label=Licence&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Fonctionnalités](#features) · [Comparaison](#comparison) · [Téléchargement](#download) · [Documentation](#documentation) · [Communauté](#community)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="La page Processus d’Argus, avec les applications triées par nom et leur consommation de ressources. Les graphiques affichent la dernière minute d’activité du processeur, de la mémoire, du disque, du réseau et du GPU.">
</picture>

<sub>Aperçu de l’interface en anglais.</sub>

<br>

Argus interroge directement les API natives de Windows en Rust. Son interface repose sur les composants natifs de GPUI Kit, avec des graphiques qui défilent à la fréquence de rafraîchissement de l’écran. Le projet tient son nom d’Argos Panoptès, le géant aux cent yeux de la mythologie grecque.

<a id="comparison"></a>

## ⚡ Comparaison avec le Gestionnaire des tâches Windows

| | Argus | Gestionnaire des tâches Windows |
| --- | --- | --- |
| Changement de page et tri | 28–52 ms | 127–871 ms |
| Démarrage à froid | 739 ms | 2970 ms |
| Historique d’utilisation des ressources | 30 jours par défaut ; affiche les processus les plus actifs à tout moment passé | Les graphiques de performances couvrent les 60 dernières secondes |
| Mesures matérielles | Température du CPU (capteurs du noyau requis) et puissance, état des disques et attributs SMART | Ni température du CPU ni état des disques |
| Dépannage | Fichiers utilisés, connexions et ports, alertes de fuites de ressources | Non disponible ; connexions et handles de fichiers via le Moniteur de ressources |

Les durées sont des médianes sur un PC au repos, du clic (pour un démarrage à froid, du lancement du programme) jusqu’à l’affichage complet de la vue cible. Sur un PC chargé, l’écart se creuse : le tri prend 2,5 secondes dans le Gestionnaire des tâches Windows, tandis qu’Argus reste sous les 100 ms. La comparaison complète et les conditions de mesure figurent dans [Comparaison avec le Gestionnaire des tâches Windows](../docs-en/start/comparison.md), en anglais.

<a id="features"></a>

## ✨ Fonctionnalités

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-fr-dark.svg"><img src="../docs/images/features/processes-fr-light.svg" width="390" alt="La page Processus passe de l’affichage par application à l’arborescence, puis une recherche de code ne garde que Visual Studio Code et ses processus enfants"></picture><br><b>Processus</b> : affichage par application, arborescence ou liste ; rechercher, trier et terminer une arborescence entière. Sélectionnez plusieurs processus pour les arrêter ou modifier leur priorité en une seule opération. Les programmes qui semblent perdre des handles ou des processus sont signalés.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-fr-dark.svg"><img src="../docs/images/features/performance-fr-light.svg" width="390" alt="La page Performances affiche l’utilisation, la vitesse, la température et la puissance du CPU, avec un graphique par cœur P et E"></picture><br><b>Performances</b> : charge par cœur, vitesse, température et puissance du CPU, ainsi que mémoire, disques (avec leur état et les attributs SMART), réseau et GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-fr-dark.svg"><img src="../docs/images/features/history-fr-light.svg" width="390" alt="Sur la page Historique, la plage 3 jours est choisie dans la liste, puis deux périodes du graphique sont sélectionnées tour à tour ; les processus les plus chargés de chacune s’affichent dessous"></picture><br><b>Historique</b> : après le choix d’une plage, un clic sur un instant du graphique affiche les processus les plus chargés à ce moment-là</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-fr-dark.svg"><img src="../docs/images/features/files-fr-light.svg" width="390" alt="Après le dépôt d’un classeur sur la fenêtre, une boîte de dialogue indique qu’Excel et l’Explorateur Windows l’utilisent, et l’un d’eux est terminé"></picture><br><b>Fichiers utilisés</b> : déposer un fichier ou un dossier sur la fenêtre affiche les processus qui l’utilisent</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-fr-dark.svg"><img src="../docs/images/features/rules-fr-light.svg" width="390" alt="Un clic droit sur HandBrake règle sa priorité sur Basse, puis active le mode d’efficacité"></picture><br><b>Menu contextuel</b> : définir la priorité, activer le mode d’efficacité ou ajouter une règle appliquée à chaque démarrage</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-fr-dark.svg"><img src="../docs/images/features/ports-fr-light.svg" width="390" alt="Une recherche de 8080 dans la page Connexions trouve le processus à l’écoute sur ce port et celui qui y est connecté, puis la connexion est fermée"></picture><br><b>Connexions et ports</b> : trouver les connexions et leurs processus par port, et les fermer</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-fr-dark.svg"><img src="../docs/images/features/ai-fr-light.svg" width="806" alt="Un client IA demande pourquoi le PC a ralenti hier après-midi et répond après avoir appelé deux outils d’Argus via MCP ; à côté, la page Historique d’Argus marque 15:05–15:20 et liste les processus les plus actifs sur cette plage"></picture><br><b>Accès IA</b> : les clients IA de cet ordinateur peuvent consulter en lecture seule les processus, les performances, l’historique, les services et les éléments de démarrage via MCP ; désactivé par défaut (<a href="../docs-en/guide/settings/ai-access.md">guide</a>, en anglais)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Services et applications au démarrage</b><br>Démarrer, arrêter ou supprimer les services, modifier leur type de démarrage, activer, désactiver ou supprimer les applications au démarrage. La page Démarrage inclut les tâches planifiées hors système et permet de filtrer la liste par la colonne « Emplacement ».</td>
<td width="50%" valign="top"><b>Zone de notification et moniteurs</b><br>L’icône de la zone de notification affiche l’utilisation du CPU en direct, les moniteurs de bureau et de barre des tâches gardent les mesures à l’écran ; <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> affiche ou masque la fenêtre</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Remplacement du Gestionnaire des tâches</b><br>Peut <a href="../docs-en/architecture/task-manager.md">remplacer le Gestionnaire des tâches Windows</a> —documentation en anglais— et s’ouvrir avec <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> ; lance de nouvelles tâches et redémarre l’Explorateur Windows. « Exécuter une nouvelle tâche » propose cinq options sous « Exécuter en tant que ».</td>
<td width="50%" valign="top"><b>Aspect et langues</b><br>Arrière-plan Mica, couleur d’accentuation et thème clair ou sombre selon Windows ; 11 langues d’interface</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Mises à jour intégrées</b><br>Canaux Stable et Bêta, téléchargement en arrière-plan et notes de version dans l’application</td>
<td width="50%" valign="top"><b>Autorisations et confidentialité</b><br>Tous les processus sont visibles avec des droits standard ; le service privilégié et le lancement administrateur sont facultatifs. Aucune télémétrie d’utilisation ni aucun rapport de plantage automatique (<a href="../PRIVACY.md#english">politique de confidentialité</a>, en anglais)</td>
</tr>
</table>

<details>
<summary><b>Ajouter Argus à un client IA</b></summary>

Activez **Autoriser les clients IA** dans le groupe **Accès IA** des paramètres, puis ajoutez Argus de l’une des façons suivantes :

- **Par le client IA** : cliquez sur **Copier l’instruction** dans la carte **Configuration par le client IA** et envoyez l’instruction à un client IA capable d’exécuter des commandes ou de modifier des fichiers, par exemple un assistant de programmation ; le client ajoute Argus à sa propre configuration MCP.
- **À la main** : cliquez sur **Copier la configuration** dans la carte **Configuration du client** et fusionnez-la avec le fichier de configuration MCP du client IA. Elle ressemble à l’exemple ci-dessous ; le chemin du programme est celui qu’affiche la carte.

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

Les clients IA peuvent seulement lire les données : ils ne peuvent ni arrêter de processus ni modifier les paramètres, et ne reçoivent ni lignes de commande, ni titres de fenêtre, ni noms de compte, ni connexions réseau ou adresses. Un client IA peut transmettre les résultats des requêtes au service de modèles qu’il utilise ; vérifiez ses règles de confidentialité avant d’activer cette option. Voir [Accès IA](../docs-en/guide/settings/ai-access.md), en anglais.

</details>

<sub>En raison des contraintes de place et de format d’image d’un README, les démonstrations ci-dessus sont des reproductions simplifiées de l’interface d’Argus, avec des processus et des données d’exemple. Elles sont fournies à titre indicatif ; l’application elle-même fait foi. Essayez l’interface interactive et la présentation des fonctions dans le navigateur sur le [site officiel](https://argustask.com/fr/), sans installer l’application.</sub>

<a id="download"></a>

## 📦 Téléchargement

La dernière version est disponible sur [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) ou sur la [page officielle de téléchargement](https://argustask.com/fr/download/).

Les différences entre la version installée et la version portable, la vérification des téléchargements et les mises à jour sont décrites dans [Installation et mises à jour](../docs-en/start/install.md), en anglais.

<a id="system-requirements"></a>

## 💻 Configuration requise

- **Système** : Windows 10 22H2, build 19045, ou version ultérieure, y compris Windows 11 ; architectures x64 et ARM64.
- **Graphiques** : périphérique graphique et pilote compatibles avec DirectX 11.

Les versions de Windows vérifiées, les différences fonctionnelles et les autorisations nécessaires sont décrites dans la [documentation de compatibilité](../docs-en/guide/hardware-data.md#system-compatibility), en anglais.

<a id="keyboard-shortcuts"></a>

## 🔑 Raccourcis clavier

| Action | Touches |
| --- | --- |
| Changer de page | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Page suivante / précédente | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Rechercher des processus | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Suspendre temporairement l’actualisation | Maintenir <kbd>Ctrl</kbd>, puis relâcher pour reprendre, sur les pages Processus et Performances |
| Ouvrir les détails | <kbd>Enter</kbd> |
| Terminer une tâche | <kbd>Alt</kbd>+<kbd>E</kbd> ou <kbd>Delete</kbd> ; <kbd>Shift</kbd>+<kbd>Delete</kbd> ignore la confirmation |
| Afficher ou masquer la fenêtre, globalement | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

La liste complète se trouve dans **Paramètres → Raccourcis clavier → Voir les raccourcis**. Le [guide d’utilisation](../docs-en/guide/README.md), en anglais, fournit d’autres explications.

<a id="documentation"></a>

## 📚 Documentation

La documentation détaillée est en anglais. La [documentation en ligne](https://argustask.com/en/docs/) propose une édition stable et une édition de développement.

| Document | Contenu |
| --- | --- |
| [Prise en main](../docs-en/start/quick-start.md) | Démarrage rapide, présentation d’Argus, installation et mises à jour, comparaison avec le Gestionnaire des tâches Windows |
| [Guide d’utilisation](../docs-en/guide/README.md) | Interface et opérations, zone de notification et raccourcis, paramètres, sources et limites des données matérielles |
| [Guide de développement](../docs-en/development/README.md) | Environnement et commandes, compilation et caches, références et mesures de performances |
| [Architecture](../docs-en/architecture/README.md) | Couches du système, flux de données, technologies et responsabilités des modules |
| [Conception](../docs-en/design/README.md) | Principes de conception, animations des graphiques, apparence et matériaux des fenêtres |
| [Problèmes connus](../docs-en/known-issues.md) | Limites de la version actuelle |
| [Journal des modifications](../changelog/fr-FR.md) | Détail des changements de chaque version |

<a id="community"></a>

## 💬 Communauté

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![Groupe QQ 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Chaîne Telegram @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Les questions d’utilisation peuvent être posées dans [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Le groupe QQ, de langue chinoise, permet de signaler des problèmes, de proposer des fonctions et d’échanger avec d’autres utilisateurs. La chaîne Telegram publie les nouvelles versions et l’actualité du projet. Les deux sont également accessibles depuis **À propos → Rejoindre le groupe QQ** et **À propos → Rejoindre la chaîne** dans Argus.

<a id="build-from-source"></a>

## 🔧 Compilation depuis les sources

Prérequis :

- Chaîne d’outils Rust `stable-x86_64-pc-windows-msvc` ou `stable-aarch64-pc-windows-msvc`, version 1.100.0 ou ultérieure.
- Node.js 26.x à partir de 26.13.1, ou 24.x LTS à partir de 24.22.3, et pnpm 12.26.0.
- Visual Studio Build Tools avec la charge de travail « Développement Desktop en C++ ».

Exécuter dans PowerShell à la racine du dépôt :

```powershell
.\start.bat           # Développement : recompile et redémarre après modification de Rust ou des ressources ; conserve l’instance actuelle en cas d’échec
.\start.bat build     # Compilation de distribution : produit target\release\argus.exe
```

Le [guide de développement](../docs-en/development/README.md), en anglais, détaille les vérifications du code, la création de l’installateur et le nettoyage des caches.

<a id="contributing"></a>

## 🤝 Contribuer

Les signalements de problèmes et les pull requests sont les bienvenus. Consulter d’abord le [guide de contribution](../.github/contributing/CONTRIBUTING.fr.md). Les vulnérabilités doivent être signalées en privé selon la [politique de sécurité](../.github/SECURITY.md), en chinois.

<a id="roadmap"></a>

## 🧭 Feuille de route

Les changements publiés figurent dans le [journal des modifications](../changelog/fr-FR.md). La [feuille de route](../docs-en/roadmap.md) (en anglais) présente les travaux prévus, dont les deux points suivants.

- [ ] **Davantage de capteurs matériels** : élargir la prise en charge du matériel grand public à l’aide du pilote officiel PawnIO ; voir le [matériel pris en charge](../docs-en/guide/hardware-data.md), en anglais.
- [ ] **Raccourcis étendus** : distinguer les modificateurs gauches et droits et accepter les combinaisons composées uniquement de modificateurs ou de deux touches ordinaires.

<a id="code-signing-policy"></a>

## 🔐 Politique de signature du code

Le service gratuit de signature du code est fourni par [SignPath.io](https://about.signpath.io/) et le certificat par [SignPath Foundation](https://signpath.org/).

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

La signature de test est intégrée. Les versions officielles sont actuellement distribuées sans signature Windows Authenticode. Lorsque la signature de production sera activée, elle couvrira l’application Argus, les auxiliaires du Gestionnaire des tâches, le désinstallateur et l’installateur compilés depuis ce dépôt par GitHub Actions. Les programmes tiers inclus conserveront leurs signatures d’origine.

- **Maintenance du code et revue** : [@Ray-lea](https://github.com/Ray-lea), responsable de la maintenance du code et de la revue des contributions externes.
- **Approbation** : [@Ray-lea](https://github.com/Ray-lea), responsable de l’approbation manuelle de chaque demande de signature de production.
- **Politique de confidentialité** : [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Elle décrit les vérifications de mises à jour activées par défaut, le recours aux proxys, les téléchargements de PawnIO à la demande, les retours volontaires et le traitement des données par des tiers.

Les mises à jour intégrées utilisent une clé de publication Minisign distincte pour vérifier les installateurs et les numéros de version. Windows Authenticode identifie le signataire d’un exécutable.

<a id="acknowledgements"></a>

## 🙏 Remerciements

Argus s’appuie sur les projets open source suivants :

| Projet | Utilisation |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Composants natifs de bureau, fenêtres, tableaux et graphiques |
| [windows-rs](https://github.com/microsoft/windows-rs) | Liaisons Rust vers les API natives de Windows |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Vérifications de développement et création des paquets Windows |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) et d’autres crates Rust | Sérialisation, requêtes réseau et fonctions de base |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Pilote signé et modules de collecte des capteurs facultatifs du noyau |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Références des registres CPU, notamment les tables AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Interfaces de télémétrie GPU |

La liste complète des composants tiers et de leurs licences figure dans [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).

Merci à la communauté [LINUX DO](https://linux.do/) pour son soutien.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-fr-dark.svg"><img src="../docs/images/supporters/bronyaicu-fr-light.svg" width="720" alt="Soutien au projet &amp; remerciements particuliers: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ Historique des étoiles et reconnaissance

Si Argus facilite le travail au quotidien, une étoile sur GitHub est une façon directe de soutenir le projet et de le faire découvrir à davantage de personnes.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Évolution du nombre d’étoiles d’Argus sur GitHub">
  </picture>
</a>

Application mise en avant dans la [vitrine officielle de GPUI Kit](https://gpui-kit.com/apps/) et présentée dans le [numéro 422 du Tech Enthusiast Weekly de Ruan Yifeng](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html) (en chinois).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 Licence

Argus est un logiciel libre distribué sous la [GNU Affero General Public License](../LICENSE), version 3 ou, au choix, toute version ultérieure (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · Gestionnaire de tâches pour Windows · © 2026 Argus contributors</sub>
</div>
