# Beitragsrichtlinien

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · [English](CONTRIBUTING.en.md) · [Español](CONTRIBUTING.es.md) · **Deutsch** · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

Vielen Dank für das Interesse an Argus. Bitte diese Hinweise vor dem Erstellen eines Issues oder Pull Requests lesen.

## Probleme melden

- Die Issue-Vorlagen decken Fehlerberichte, fehlerhafte Messwerte, Hardwareunterstützung, Funktionsvorschläge und Übersetzungsprobleme ab; allgemeine Anwendungsfragen gehören in [Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Jeder Issue sollte genau ein Problem oder Anliegen behandeln.
- Vor einem Funktionsvorschlag die [nicht geplanten Anforderungen](../../docs/not-planned.md) (auf Chinesisch) prüfen.
- Fehlerberichte und Meldungen zu auffälligen Messwerten erfordern Diagnoseinformationen: Auf der Seite **Info** auf **Diagnoseinformationen kopieren** klicken und den Inhalt einfügen (Version, Laufzeitstatus, Hardware- und Anzeigeeinstellungen). Falls Argus nicht startet, bitte vollständige Argus-Version, Windows-Version und Installationsart angeben.
- Fehlerberichte und Meldungen zu fehlerhaften Messwerten müssen Diagnoseprotokolle enthalten; Issues ohne Protokolle werden direkt geschlossen. Die Protokolle finden sich unter **Info → Protokollordner öffnen**. Startet Argus nicht, in der Adressleiste des Datei-Explorers `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` eingeben. Protokolle für den betreffenden Zeitraum anhängen sowie Zeitpunkt und Zeitzone angeben. Bei Systemabstürzen oder Bluescreens vorhandene Protokolle verwenden und den Fehler nicht erneut auslösen.
- Meldet Argus, dass Hardware noch nicht unterstützt wird, bitte die Vorlage zur Hardwareunterstützung verwenden: unter **Info → Hardwareunterstützung** auf **Anzeigen** und dann auf **Bericht kopieren** klicken und den Inhalt einfügen. Protokolle sind nicht erforderlich. Inhalt des Berichts und weiterer Ablauf: [Hardwareunterstützung](../../docs/guide/hardware-support.md) (auf Chinesisch). Vor eigenem Code bitte [Neue Hardware unterstützen](../../docs/development/hardware-support.md) (auf Chinesisch) lesen.
- Sicherheitslücken nicht öffentlich melden, sondern vertraulich gemäß der [Sicherheitsrichtlinie](../SECURITY.md) (auf Chinesisch).

## Übersetzungen beitragen

Argus hat die Obergrenze von 15 integrierten Oberflächensprachen erreicht. Für eine weitere Sprache erstellen Sie eine `.argusplugin`-Datei und teilen sie in der Kategorie [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins). Die [angeheftete Anleitung auf Englisch und Chinesisch](https://github.com/Ray-lea/Argus/discussions/913) erklärt, wie Sie ein Plug-in veröffentlichen und aktualisieren.

Für Korrekturen an bestehenden Übersetzungen verwenden Sie die Vorlage **Translation issue** oder reichen Sie einen Pull Request mit Änderungen an `locales/` ein.

## Pull Requests

- Größere Änderungen (neue Funktionen, Architekturanpassungen, neue Abhängigkeiten) zuerst mit den [nicht geplanten Anforderungen](../../docs/not-planned.md) (auf Chinesisch) abgleichen und dann in einem Issue besprechen.
- Jeder Pull Request behandelt genau ein Thema.
- Funktionen, die Administratorrechte oder einen Kerneltreiber erfordern, vorab in einem Issue hinsichtlich Notwendigkeit und Sicherheitsgrenzen erläutern.

> [!IMPORTANT]
> Pull Requests mit Änderungen an der Benutzeroberfläche müssen gründlich geprüft und mit Screenshots sowie Bildschirmaufnahmen belegt werden, insbesondere bei größeren Überarbeitungen. Jedes UI-Design muss modernen UI-Standards entsprechen und zum bestehenden App-Design passen; siehe [Designprinzipien](../../docs/design/README.md) (auf Chinesisch). Minderwertige Frontend-Designbeiträge werden nicht angenommen; Pull Requests, die diese Anforderungen nicht erfüllen, werden direkt geschlossen.

### PR-Beschreibung

- Die [PR-Vorlage](../pull_request_template.md) mit Änderungsübersicht, Motivation, Ansatz, Details, Auswirkungen und Verifizierung ausfüllen; Referenzen, neue Funktionen und Optimierungsübersichten bei Bedarf ergänzen. Der Text kann auf Chinesisch oder Englisch verfasst werden; einfache Änderungen knapp halten.
- Bei neuen Funktionen Einstiegspunkt, Bedienungsschritte, Standardzustand, Geltungsbereich und Ergebnisse beschreiben, einschließlich fehlender Daten, nicht verfügbarer Aktionen oder bereits erreichter Zielzustände. Bei Änderungen an Einstellungen, Verlaufsformaten, IPC oder Berechtigungen Kompatibilität und Upgrade-Auswirkungen erläutern. Bei Abhängigkeiten von anderen PRs die Merge-Reihenfolge angeben und einen Vergleichslink für den eigenständigen Diff bereitstellen.
- UI-Änderungen erfordern Screenshots der laufenden Anwendung nach der Änderung (Layout, Stil, Texte, Interaktion und Darstellungsfehler). Bei Anpassungen bestehender Oberflächen wird ein Vorher-Nachher-Vergleich empfohlen; Änderungen an Interaktion, Animation, Scrollverhalten oder größere Neugestaltungen erfordern zusätzlich eine Bildschirmaufnahme oder Bildfolge. Bilder im PR-Text hochladen oder einbetten und Seitenzustand, Sprache, Design, Fenstergröße und Skalierung angeben; bei Mock-Daten entsprechend kennzeichnen. Nur das relevante Fenster oder den relevanten Bereich erfassen; siehe [Screenshots und Aufnahmen](../../docs/development/gpui/verification.md#截图与录制) (auf Chinesisch).
- Der Verifizierungsnachweis umfasst Commit oder Build-Version, Umgebung, Datenquelle, Schritte oder Befehle, erwartete und tatsächliche Ergebnisse sowie nicht abgedeckte Szenarien samt Begründung. Bei bereits bestehenden Fehlern auf `main` den Basis-Commit sowie Vergleichsergebnisse unter gleicher Umgebung und gleichem Befehl angeben. Ändern nachfolgende Commits das Verhalten, Beschreibung, Screenshots und Verifizierung entsprechend aktualisieren.

### Entwicklungsumgebung

Voraussetzungen, häufige Befehle und Prüfmethoden stehen im [Entwicklungsleitfaden](../../docs/development/README.md) (auf Chinesisch), der Codeaufbau in der [Architektur](../../docs/architecture/README.md) (auf Chinesisch).

### Prüfungen vor dem Einreichen

- Lokale Prüfungen passend zum Änderungsumfang durchführen: Dokumentation gemäß [Dokumentationsrichtlinien](../../docs/development/docs-style.md) (auf Chinesisch) verfassen, `pnpm docs:lint` ausführen sowie Diffs und Fakten prüfen; Kommentare prüfen; Sprachdateien formatieren und `pnpm i18n` ausführen; für Rust- und Skriptänderungen relevante Tests und Kompilierungsprüfungen laufen lassen; bei UI-Änderungen Darstellung und Interaktion direkt prüfen.
- Vor einer regulären Veröffentlichung oder bei weitreichenden Änderungen (öffentliche Schnittstellen, Datenformate, Abhängigkeiten, Build-Kette), die lokal schwer abzugrenzen sind, das vollständige `start.bat check` ausführen: Biome, Dokumentationsprüfung, Sprachprüfung, Codegenerierung, Skripttests, rustfmt, Clippy (`-D warnings`) und Rust-Tests. GitHub Actions führt bei PRs weiterhin die vollständige Prüfung sowie Commitlint, Schwachstellenprüfungen und Drittanbieter-Lizenzhinweise aus.
- Bei Änderungen mit dauerhaftem Ressourcenaufwand (Abtastung, Rendering, Animation, Caching, Scheduling) Vergleichsmessungen und Messbedingungen gemäß [Leistungsbasis und Messung](../../docs/development/performance.md) (auf Chinesisch) beifügen; bei statischem Layout und Texten die betroffenen Ansichten prüfen. Ruckler und Leistungsrückgänge gelten als Fehler.
- Bei Verhaltensänderungen (Tastenkombinationen, Einstellungen, Standardwerte, Modulzuständigkeiten) die zugehörige Dokumentation und betroffene Website-Demos aktualisieren. Nach Änderungen an Abhängigkeiten `node scripts/notices.mjs` ausführen und die aktualisierte `THIRD-PARTY-NOTICES.txt` committen.

### Commit-Nachrichten

Commit-Nachrichten und PR-Titel müssen [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) im Format `<type>(<scope>): <Beschreibung>` folgen. In Pull Requests wird dies automatisch geprüft; lokal lässt sich Folgendes ausführen:

```bash
pnpm commitlint origin/main..HEAD
```

Gültige Typen, Scopes und Beispiele siehe [Commits und Releases](../../docs/development/release.md#提交信息) (auf Chinesisch).

### Code-Konventionen

- UI-Texte verwenden sachliches Schriftchinesisch; neue oder geänderte Texte über alle unterstützten Sprachen synchronisieren und den [Mehrsprachigkeitsleitfaden samt Glossar](../../docs/development/i18n.md) (auf Chinesisch) beachten. Codekommentare werden auf Englisch verfasst.
- Die Erfassungsschicht nutzt ausschließlich native NT- und Win32-APIs ohne WMI und muss mit Standardbenutzerrechten funktionieren.
- Textdateien verwenden LF-Zeilenenden, `.bat`-Dateien CRLF.

## KI-gestützte Beiträge

Bei Issues und Pull Requests, die mit KI-Unterstützung erstellt wurden, muss dies im Text angegeben und das genaue Modell samt Version genannt werden. Sowohl für Textüberarbeitung als auch für Code und Dokumentation sind der konkrete Modellname und die Versionsnummer anzugeben — nicht lediglich „AI“ oder ein Werkzeugname.

Rein KI-generierte Issues ohne Kontext, menschliche Prüfung oder klare Beschreibung der konkreten Situation werden direkt geschlossen.

## Lizenz

Beiträge zu diesem Repository stehen unter derselben Lizenz wie das Projekt: [GNU Affero General Public License Version 3 oder höher](../../LICENSE) (`AGPL-3.0-or-later`).
