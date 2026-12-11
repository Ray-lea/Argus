<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Argus-Logo">

# Argus

**Ein schneller, moderner und informativer Task-Manager für Windows**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="README.en.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-inactive-dark.svg"><img src="../docs/images/languages/en-inactive-light.svg" alt="English" height="32"></picture></a>
  <a href="README.es.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-inactive-dark.svg"><img src="../docs/images/languages/es-inactive-light.svg" alt="Español" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-active-dark.svg"><img src="../docs/images/languages/de-active-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="README.ja.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-inactive-dark.svg"><img src="../docs/images/languages/ja-inactive-light.svg" alt="日本語" height="32"></picture></a>
  <a href="README.ko.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ko-inactive-dark.svg"><img src="../docs/images/languages/ko-inactive-light.svg" alt="한국어" height="32"></picture></a>
  <br>
  <a href="README.fr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-inactive-dark.svg"><img src="../docs/images/languages/fr-inactive-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/de/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/de-dark.svg"><img src="../docs/images/website/de-light.svg" alt="Website und Live-Demo"></picture></a>

[![Aktuelle Version](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases=&sort=semver&label=Aktuelle+Version&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Downloads](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=Downloads&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Plattform](https://img.shields.io/static/v1?label=Plattform&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Lizenz](https://img.shields.io/static/v1?label=Lizenz&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Funktionen](#features) · [Vergleich](#comparison) · [Download](#download) · [Dokumentation](#documentation) · [Community](#community)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="Die Prozessseite von Argus mit alphabetisch sortierten Apps und deren Ressourcenverbrauch. Die Diagramme zeigen die letzte Minute der CPU-, Speicher-, Datenträger-, Netzwerk- und GPU-Auslastung.">
</picture>

<sub>Vorschau mit englischer Benutzeroberfläche.</sub>

<br>

Argus fragt die nativen Windows-APIs direkt über Rust ab. Die Oberfläche verwendet native Komponenten von GPUI Kit; die Diagramme bewegen sich flüssig mit der Bildwiederholrate des Displays. Namensgeber ist Argus Panoptes, der hundertäugige Riese aus der griechischen Mythologie.

<a id="comparison"></a>

## ⚡ Vergleich mit dem Windows-Task-Manager

| | Argus | Windows-Task-Manager |
| --- | --- | --- |
| Seitenwechsel und Sortieren | 28–52 ms | 127–871 ms |
| Kaltstart | 739 ms | 2970 ms |
| Verlauf der Ressourcennutzung | Standardmäßig 30 Tage; zeigt die aktivsten Prozesse zu jedem früheren Zeitpunkt | Leistungsdiagramme zeigen die letzten 60 Sekunden |
| Hardwaremesswerte | CPU-Temperatur (erfordert Kernelsensoren) und Leistungsaufnahme, Datenträgerzustand und SMART-Attribute | Weder CPU-Temperatur noch Datenträgerzustand |
| Fehlersuche | Dateisperren, Verbindungen und Ports, Hinweise auf Ressourcenlecks | Nicht vorhanden; Verbindungen und Dateihandles nur über den Ressourcenmonitor |

Die Zeiten sind Mediane auf einem PC im Leerlauf, vom Mausklick (beim Kaltstart vom Programmstart) bis zur vollständigen Anzeige der Zielansicht. Auf einem ausgelasteten PC wächst der Abstand: Das Sortieren dauert im Windows-Task-Manager 2,5 Sekunden, in Argus weiterhin unter 100 ms. Den vollständigen Vergleich und die Messbedingungen beschreibt der [Vergleich mit dem Windows-Task-Manager](../docs-en/start/comparison.md) auf Englisch.

<a id="features"></a>

## ✨ Funktionen

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-de-dark.svg"><img src="../docs/images/features/processes-de-light.svg" width="390" alt="Die Seite Prozesse wechselt von der App-Ansicht zur Prozessstruktur; eine Suche nach code lässt Visual Studio Code und seine untergeordneten Prozesse übrig"></picture><br><b>Prozesse</b>: Ansicht nach App, als Prozessstruktur oder Liste; suchen, sortieren und ganze Strukturen beenden. Mehrere Prozesse lassen sich gemeinsam beenden oder in ihrer Priorität ändern. Programme, die anscheinend Handles oder Prozesse verlieren, werden markiert.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-de-dark.svg"><img src="../docs/images/features/performance-de-light.svg" width="390" alt="Die Seite Leistung zeigt Auslastung, Geschwindigkeit, Temperatur und Leistung der CPU mit einem Diagramm je P- und E-Kern"></picture><br><b>Leistung</b>: CPU-Last je Kern, Takt, Temperatur und Leistungsaufnahme sowie Arbeitsspeicher, Datenträger mit Zustand und SMART-Attributen, Netzwerk und GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-de-dark.svg"><img src="../docs/images/features/history-de-light.svg" width="390" alt="Auf der Seite Verlauf wird in der Liste der Zeiträume „3 Tage“ gewählt, dann werden nacheinander zwei Abschnitte im Diagramm angeklickt; darunter erscheinen jeweils die aktivsten Prozesse"></picture><br><b>Verlauf</b>: nach Wahl des Zeitraums zeigt ein Klick auf einen Zeitpunkt im Diagramm die damals aktivsten Prozesse</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-de-dark.svg"><img src="../docs/images/features/files-de-light.svg" width="390" alt="Nach dem Ziehen einer Tabelle auf das Fenster listet ein Dialog Excel und den Windows-Explorer als verwendende Prozesse auf; einer davon wird beendet"></picture><br><b>Dateisperren</b>: Datei oder Ordner auf das Fenster ziehen, um die verwendenden Prozesse aufzulisten</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-de-dark.svg"><img src="../docs/images/features/rules-de-light.svg" width="390" alt="Per Rechtsklick auf HandBrake wird die Priorität auf Niedrig gesetzt und danach der Effizienzmodus aktiviert"></picture><br><b>Kontextmenü</b>: Priorität festlegen, Effizienzmodus aktivieren oder eine Regel für jeden Start hinzufügen</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-de-dark.svg"><img src="../docs/images/features/ports-de-light.svg" width="390" alt="Eine Suche nach 8080 auf der Seite Verbindungen findet den Prozess, der den Port abhört, und den damit verbundenen Prozess; die Verbindung wird geschlossen"></picture><br><b>Verbindungen und Ports</b>: Verbindungen und ihre Prozesse nach Port finden und schließen</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-de-dark.svg"><img src="../docs/images/features/ai-de-light.svg" width="806" alt="Ein KI-Client fragt, warum der PC gestern Nachmittag langsam wurde, und antwortet, nachdem er über MCP zwei Werkzeuge von Argus aufgerufen hat; daneben markiert die Verlaufsseite von Argus 15:05–15:20 und listet die aktivsten Prozesse dieses Zeitraums"></picture><br><b>KI-Zugriff</b>: KI-Clients auf diesem Computer können über MCP Prozesse, Leistung, Verlauf, Dienste und Autostartelemente nur lesend abfragen; standardmäßig ausgeschaltet (<a href="../docs-en/guide/settings/ai-access.md">Anleitung</a> auf Englisch)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Dienste und Autostart-Apps</b><br>Dienste starten, beenden und löschen, den Starttyp ändern, Autostart-Apps aktivieren, deaktivieren oder löschen. Der Autostart zeigt auch geplante Aufgaben außerhalb der Systemaufgaben und lässt sich nach Speicherort filtern.</td>
<td width="50%" valign="top"><b>Infobereich und Anzeigen</b><br>Das Symbol im Infobereich zeigt die CPU-Auslastung live, Desktop- und Taskleistenanzeige halten Messwerte sichtbar; <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> blendet das Fenster jederzeit ein oder aus</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Task-Manager ersetzen</b><br>Kann den <a href="../docs-en/architecture/task-manager.md">Windows-Task-Manager ersetzen</a> —Dokumentation auf Englisch— und auf <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> öffnen; führt neue Aufgaben aus und startet den Windows-Explorer neu. „Neue Aufgabe ausführen“ bietet unter „Ausführen als“ fünf Optionen.</td>
<td width="50%" valign="top"><b>Oberfläche und Sprachen</b><br>Mica-Hintergrund, Akzentfarbe sowie helles oder dunkles Design folgen Windows; 11 Oberflächensprachen</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Updates in der Anwendung</b><br>Stabile und Beta-Versionen, Download im Hintergrund, Änderungen in der Anwendung einsehbar</td>
<td width="50%" valign="top"><b>Berechtigungen und Datenschutz</b><br>Alle Prozesse sind mit Standardrechten sichtbar; privilegierter Dienst und Administratorstart sind optional. Keine Nutzungstelemetrie und keine automatischen Absturzberichte (<a href="../PRIVACY.md#english">Datenschutzrichtlinie</a> auf Englisch)</td>
</tr>
</table>

<details>
<summary><b>Argus in einem KI-Client hinzufügen</b></summary>

Zuerst in den Einstellungen in der Gruppe **KI-Zugriff** die Option **KI-Clients zulassen** einschalten, dann Argus auf eine der beiden Arten hinzufügen:

- **Durch den KI-Client**: Auf der Karte **Einrichtung durch den KI-Client** auf **Anweisung kopieren** klicken und die Anweisung an einen KI-Client senden, der Befehle ausführen oder Dateien bearbeiten kann, etwa einen Programmierassistenten; der Client trägt Argus in seine eigene MCP-Konfiguration ein.
- **Von Hand**: Auf der Karte **Client einrichten** auf **Konfiguration kopieren** klicken und den Inhalt in die MCP-Konfigurationsdatei des KI-Clients übernehmen. Er ähnelt dem folgenden Beispiel; maßgeblich ist der auf der Karte angezeigte Programmpfad.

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

KI-Clients können nur Daten lesen, aber keine Prozesse beenden oder Einstellungen ändern; Befehlszeilen, Fenstertitel, Kontonamen, Netzwerkverbindungen und Adressen erhalten sie nicht. Ein KI-Client kann Abfrageergebnisse an den von ihm genutzten Modelldienst senden; vor dem Einschalten daher die Datenschutzbestimmungen des Clients prüfen. Einzelheiten enthält die Anleitung [KI-Zugriff](../docs-en/guide/settings/ai-access.md) (auf Englisch).

</details>

<sub>Aufgrund der Platz- und Bildformatgrenzen einer README sind die obigen Demos vereinfachte Nachzeichnungen der Argus-Oberfläche mit Beispielprozessen und -daten. Sie dienen nur zur Orientierung; maßgeblich ist die Anwendung selbst. Die interaktive Oberfläche und die Funktionsübersicht können auf der [offiziellen Website](https://argustask.com/de/) direkt im Browser ausprobiert werden, ohne Installation.</sub>

<a id="download"></a>

## 📦 Download

Die aktuelle Version steht unter [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) oder auf der [offiziellen Downloadseite](https://argustask.com/de/download/) bereit.

Die Unterschiede zwischen installierter und portabler Version, die Prüfung der Downloads und Updates beschreibt [Installation und Updates](../docs-en/start/install.md) auf Englisch.

<a id="system-requirements"></a>

## 💻 Systemanforderungen

- **Betriebssystem**: Windows 10 22H2, Build 19045, oder neuer, einschließlich Windows 11; x64 und ARM64.
- **Grafik**: Grafikgerät und Treiber mit Unterstützung für DirectX 11.

Geprüfte Windows-Versionen, Funktionsunterschiede und erforderliche Berechtigungen beschreibt die [Kompatibilitätsübersicht](../docs-en/guide/hardware-data.md#system-compatibility) auf Englisch.

<a id="keyboard-shortcuts"></a>

## 🔑 Tastenkombinationen

| Aktion | Tasten |
| --- | --- |
| Seite wechseln | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Nächste / vorherige Seite | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Prozesse suchen | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Aktualisierung vorübergehend anhalten | <kbd>Ctrl</kbd> gedrückt halten; zum Fortsetzen loslassen, auf den Seiten Prozesse und Leistung |
| Details öffnen | <kbd>Enter</kbd> |
| Task beenden | <kbd>Alt</kbd>+<kbd>E</kbd> oder <kbd>Delete</kbd>; <kbd>Shift</kbd>+<kbd>Delete</kbd> überspringt die Bestätigung |
| Fenster global ein- oder ausblenden | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

Die vollständige Liste steht unter **Einstellungen → Tastenkombinationen → Tastenkombinationen anzeigen**. Weitere Bedienhinweise enthält die [Benutzeranleitung](../docs-en/guide/README.md) auf Englisch.

<a id="documentation"></a>

## 📚 Dokumentation

Die ausführliche Dokumentation ist auf Englisch verfasst. Die [Online-Dokumentation](https://argustask.com/en/docs/) bietet eine stabile und eine Entwicklungsausgabe.

| Dokument | Inhalt |
| --- | --- |
| [Erste Schritte](../docs-en/start/quick-start.md) | Schnellstart, Einführung in Argus, Installation und Updates, Vergleich mit dem Windows-Task-Manager |
| [Benutzeranleitung](../docs-en/guide/README.md) | Oberfläche und Bedienung, Infobereich und Tastenkombinationen, Einstellungen, Hardwaredaten und deren Grenzen |
| [Entwicklungsanleitung](../docs-en/development/README.md) | Umgebung und Befehle, Builds und Caches, Leistungsreferenzen und Messverfahren |
| [Architektur](../docs-en/architecture/README.md) | Systemschichten, Datenfluss, Technologien und Modulaufgaben |
| [Design](../docs-en/design/README.md) | Gestaltungsprinzipien, Diagrammanimationen, Fenster und Materialien |
| [Bekannte Probleme](../docs-en/known-issues.md) | Bekannte Einschränkungen der aktuellen Version |
| [Änderungsprotokoll](../changelog/de-DE.md) | Detaillierte Änderungen jeder Version |

<a id="community"></a>

## 💬 Community

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![QQ-Gruppe 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Telegram-Kanal @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Fragen zur Nutzung können in [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a) gestellt werden. In der chinesischsprachigen QQ-Gruppe können Probleme gemeldet, Funktionen vorgeschlagen und Erfahrungen ausgetauscht werden. Der Telegram-Kanal veröffentlicht Neuigkeiten zu Versionen und zum Projekt. Beide sind auch über **Info → QQ-Gruppe beitreten** und **Info → Kanal beitreten** in Argus erreichbar.

<a id="build-from-source"></a>

## 🔧 Aus dem Quellcode bauen

Voraussetzungen:

- Rust-Toolchain `stable-x86_64-pc-windows-msvc` oder `stable-aarch64-pc-windows-msvc`, Version 1.100.0 oder neuer.
- Node.js 26.x ab 26.13.1 oder 24.x LTS ab 24.22.3 sowie pnpm 12.26.0.
- Visual Studio Build Tools mit der Workload „Desktopentwicklung mit C++“.

Im Stammverzeichnis des Repositorys mit PowerShell ausführen:

```powershell
.\start.bat           # Entwicklung: Rust- und Ressourcenänderungen lösen Neubau und Neustart aus; bei Fehlern läuft die bisherige Instanz weiter
.\start.bat build     # Release-Build: erzeugt target\release\argus.exe
```

Codeprüfungen, das Erstellen des Installationsprogramms und die Cache-Bereinigung erläutert die [Entwicklungsanleitung](../docs-en/development/README.md) auf Englisch.

<a id="contributing"></a>

## 🤝 Mitwirken

Fehlermeldungen und Pull Requests sind willkommen. Vor einer Mitarbeit bitte die [Beitragsrichtlinien](../.github/contributing/CONTRIBUTING.de.md) lesen. Sicherheitslücken werden vertraulich nach der chinesischsprachigen [Sicherheitsrichtlinie](../.github/SECURITY.md) gemeldet.

<a id="roadmap"></a>

## 🧭 Roadmap

Veröffentlichte Änderungen stehen im [Änderungsprotokoll](../changelog/de-DE.md), geplante Arbeiten in der [Roadmap](../docs-en/roadmap.md) (auf Englisch). Zu den aktuellen Vorhaben gehören die folgenden Punkte.

- [ ] **Weitere Hardwaresensoren**: Unterstützung zusätzlicher Consumer-Hardware über den offiziellen PawnIO-Treiber; siehe [Hardwareabdeckung](../docs-en/guide/hardware-data.md) auf Englisch.
- [ ] **Erweiterte Tastenkombinationen**: linke und rechte Modifikatortasten unterscheiden sowie Kombinationen nur aus Modifikatoren oder aus zwei gewöhnlichen Tasten unterstützen.

<a id="code-signing-policy"></a>

## 🔐 Richtlinie zur Codesignierung

Die kostenlose Codesignierung wird von [SignPath.io](https://about.signpath.io/) bereitgestellt, das Zertifikat von der [SignPath Foundation](https://signpath.org/).

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Testsignierung ist integriert. Offizielle Veröffentlichungen werden derzeit ohne Windows-Authenticode-Signaturen ausgeliefert. Sobald die Produktionssignierung aktiviert ist, umfasst sie die Argus-Anwendung, Task-Manager-Hilfsprogramme sowie Deinstallations- und Installationsprogramme, die GitHub Actions aus dem Quellcode dieses Repositorys erstellt. Mitgelieferte Drittprogramme behalten ihre ursprünglichen Signaturen.

- **Codepflege und Reviews**: [@Ray-lea](https://github.com/Ray-lea), zuständig für die Pflege des Codes und die Prüfung externer Beiträge.
- **Freigaben**: [@Ray-lea](https://github.com/Ray-lea), zuständig für die manuelle Genehmigung jeder Produktionssignierung.
- **Datenschutzrichtlinie**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Beschreibt standardmäßig aktivierte Updateprüfungen, Proxy-Ausweichrouten, PawnIO-Downloads bei Bedarf, freiwillige Rückmeldungen und die Datenverarbeitung durch Dritte.

Updates innerhalb der Anwendung verwenden einen separaten Minisign-Veröffentlichungsschlüssel zur Prüfung von Installationspaketen und Versionsnummern. Windows Authenticode identifiziert den Unterzeichner einer ausführbaren Datei.

<a id="acknowledgements"></a>

## 🙏 Danksagungen

Argus baut auf den folgenden Open-Source-Projekten auf:

| Projekt | Verwendung |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Native Desktopkomponenten, Fenster, Tabellen und Diagramme |
| [windows-rs](https://github.com/microsoft/windows-rs) | Rust-Anbindungen an native Windows-APIs |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Entwicklungsprüfungen und Windows-Paketierung |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) und weitere Rust-Crates | Serialisierung, Netzwerkanfragen und weitere Grundlagen |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Signierter Treiber und Erfassungsmodule für die optionalen Kernelsensoren |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Referenzen für CPU-Registerlayouts, etwa AMD-SMU-Tabellen |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Schnittstellen für GPU-Telemetrie |

Alle Drittkomponenten und ihre Lizenzhinweise sind in [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt) aufgeführt.

Vielen Dank an die Community [LINUX DO](https://linux.do/) für ihre Unterstützung.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-de-dark.svg"><img src="../docs/images/supporters/bronyaicu-de-light.svg" width="720" alt="Projektunterstützung &amp; besonderer Dank: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ GitHub-Sterne und Anerkennung

Wenn Argus im Alltag hilfreich ist, unterstützt ein Stern auf GitHub das Projekt und macht es für weitere Interessierte sichtbar.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Entwicklung der GitHub-Sterne von Argus">
  </picture>
</a>

Ausgewählt für den [offiziellen App-Showcase von GPUI Kit](https://gpui-kit.com/apps/) und vorgestellt in [Ausgabe 422 von Ruan Yifengs Tech Enthusiast Weekly](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html) (auf Chinesisch).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 Lizenz

Argus ist freie Software unter der [GNU Affero General Public License](../LICENSE), Version 3 oder (nach eigener Wahl) einer späteren Version (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · Task-Manager für Windows · © 2026 Argus contributors</sub>
</div>
