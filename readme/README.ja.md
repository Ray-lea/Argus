<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Argus のロゴ">

# Argus

**高速でモダンな、情報豊富な Windows タスク マネージャー**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="README.en.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-inactive-dark.svg"><img src="../docs/images/languages/en-inactive-light.svg" alt="English" height="32"></picture></a>
  <a href="README.es.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-inactive-dark.svg"><img src="../docs/images/languages/es-inactive-light.svg" alt="Español" height="32"></picture></a>
  <a href="README.de.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-inactive-dark.svg"><img src="../docs/images/languages/de-inactive-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-active-dark.svg"><img src="../docs/images/languages/ja-active-light.svg" alt="日本語" height="32"></picture></a>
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

<a href="https://argustask.com/ja/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/ja-dark.svg"><img src="../docs/images/website/ja-light.svg" alt="公式サイトとデモ"></picture></a>

[![最新バージョン](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases=&sort=semver&label=%E6%9C%80%E6%96%B0%E3%83%90%E3%83%BC%E3%82%B8%E3%83%A7%E3%83%B3&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![ダウンロード](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=%E3%83%80%E3%82%A6%E3%83%B3%E3%83%AD%E3%83%BC%E3%83%89&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![動作環境](https://img.shields.io/static/v1?label=%E5%8B%95%E4%BD%9C%E7%92%B0%E5%A2%83&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![ライセンス](https://img.shields.io/static/v1?label=%E3%83%A9%E3%82%A4%E3%82%BB%E3%83%B3%E3%82%B9&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

<!-- sponsors:start · node scripts/sponsors.mjs -->
<p align="center">
  <b>スポンサー</b> · <a href="mailto:contact@argustask.com">スポンサーになる</a>
  <br>
  <a href="https://zhenapi.ai/p/argus" target="_blank" rel="sponsored noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/sponsors/zhenapi-en-dark.svg"><img src="../docs/images/sponsors/zhenapi-en-light.svg" width="332" height="84" alt="ZhenAPI — Real official LLM APIs, clear pricing."></picture></a>
</p>
<!-- sponsors:end -->

[機能](#features) · [比較](#comparison) · [ダウンロード](#download) · [ドキュメント](#documentation) · [コミュニティ](#community)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="アプリを名前順に並べた Argus のプロセス画面。各プロセスのリソース使用量と、直近 1 分間の CPU、メモリ、ディスク、ネットワーク、GPU のグラフを表示。">
</picture>

<sub>プレビュー画像は英語表示です。</sub>

<br>

Argus は Rust から Windows のネイティブ API を直接呼び出し、GPUI Kit のネイティブ コンポーネントで画面を構築しています。グラフはディスプレイのリフレッシュ レートに合わせて滑らかに動きます。名前は、ギリシャ神話に登場する百の目を持つ巨人アルゴス（Argus Panoptes）に由来します。

<a id="comparison"></a>

## ⚡ Windows タスク マネージャーとの比較

| | Argus | Windows タスク マネージャー |
| --- | --- | --- |
| ページ切り替えと並べ替え | 28–52 ms | 127–871 ms |
| コールド スタート | 739 ms | 2970 ms |
| リソース使用状況の履歴 | 既定で 30 日間保持し、過去の任意の時点で最も負荷の高いプロセスを表示 | パフォーマンスのグラフは直近 60 秒のみ |
| ハードウェアの測定値 | CPU 温度（カーネル センサーが必要）と消費電力、ディスクの正常性と SMART 属性 | CPU 温度とディスクの正常性は表示しない |
| トラブルシューティング | ファイルの使用状況、接続とポート、リソース リークの通知 | なし。接続とファイル ハンドルはリソース モニターで確認 |

時間は、アイドル状態の PC で、クリック（コールド スタートではプログラムの起動）から目的の画面がウィンドウにすべて表示されるまでを計測した中央値です。高負荷の PC では差がさらに広がり、Windows タスク マネージャーの並べ替えには 2.5 秒かかりますが、Argus は 100 ms 未満のままです。比較の全体と計測条件は [Windows タスク マネージャーとの比較](../docs-en/start/comparison.md)（英語）を参照してください。

<a id="features"></a>

## ✨ 機能

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-ja-dark.svg"><img src="../docs/images/features/processes-ja-light.svg" width="390" alt="プロセス ページでアプリ別表示からプロセス ツリーに切り替え、code を検索して Visual Studio Code と子プロセスに絞り込む"></picture><br><b>プロセス</b>：アプリ別、プロセス ツリー、一覧、分布で表示。複数のフィールドを組み合わせた検索、ユーザー名などによる並べ替え、ツリー全体の終了、複数プロセスの一括終了や優先度変更、CPU コアの選択、プロセス検査（ハンドル・モジュール・スレッド）に対応。32 ビット、署名なし、応答なしのプログラムとリソース リークの疑いを名前の横に表示。</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-ja-dark.svg"><img src="../docs/images/features/performance-ja-light.svg" width="390" alt="パフォーマンス ページに CPU の使用率、速度、温度、消費電力と、P コア・E コアごとのグラフが表示される"></picture><br><b>パフォーマンス</b>：CPU のコア別負荷、速度、温度、消費電力、ネットワーク通信量に加え、メモリ、ディスク（SMART）、GPU の詳細と NPU 使用率</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-ja-dark.svg"><img src="../docs/images/features/history-ja-light.svg" width="390" alt="履歴ページの期間の一覧で 3 日を選び、グラフ上の 2 つの時間帯を順にクリックすると、それぞれの時間帯で最もビジーなプロセスが下に表示される"></picture><br><b>履歴</b>：期間を選んでグラフ上の時刻をクリックすると、その時点で最もビジーなプロセスを表示</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-ja-dark.svg"><img src="../docs/images/features/files-ja-light.svg" width="390" alt="スプレッドシートをウィンドウにドロップすると、使用中の Excel とエクスプローラーがダイアログに表示され、その一方を終了する"></picture><br><b>ファイルの使用状況</b>：ファイルやフォルダーをウィンドウにドロップすると、使用中のプロセスを一覧表示</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-ja-dark.svg"><img src="../docs/images/features/rules-ja-light.svg" width="390" alt="HandBrake を右クリックして優先度を低に設定し、続けて効率モードを有効にする"></picture><br><b>右クリック メニュー</b>：優先度を設定し、効率モードを有効にできます。<a href="../docs-en/guide/settings/rules.md">プロセスのルール</a>で起動時に CPU コアと CPU、I/O、メモリの優先度を自動設定できます</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-ja-dark.svg"><img src="../docs/images/features/ports-ja-light.svg" width="390" alt="接続ページで 8080 を検索し、ポートを待ち受けるプロセスと接続中のプロセスを見つけて接続を閉じる"></picture><br><b>接続とポート</b>：ポート番号で接続と関連プロセスを検索し、切断できます</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-ja-dark.svg"><img src="../docs/images/features/ai-ja-light.svg" width="806" alt="AI クライアントが昨日の午後に PC が重くなった理由を尋ね、MCP 経由で Argus のツールを 2 つ呼び出してから回答する。横の Argus の履歴ページでは 15:05–15:20 が示され、その間に最も負荷の高かったプロセスが表示される"></picture><br><b>AI アクセス</b>：このコンピューターの AI クライアントが MCP を通じて、プロセス、パフォーマンス、履歴、サービス、スタートアップ項目を読み取り専用で照会できます。既定ではオフです（<a href="../docs-en/guide/settings/ai-access.md">説明</a>は英語）</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>サービスとスタートアップ</b><br>サービスの開始・停止・削除とスタートアップの種類の変更、スタートアップ アプリの有効化・無効化・削除。スタートアップにはシステム以外のスケジュールされたタスクも表示され、場所で絞り込めます。</td>
<td width="50%" valign="top"><b>通知領域とモニター</b><br>通知領域のアイコンに CPU、メモリ、GPU、GPU メモリ、ディスクのアクティブ時間、NPU のいずれかを表示。デスクトップ モニターとタスク バー モニターは、プレビュー上で測定値をドラッグしてグループ化でき、スタイル、グラフ、色、間隔も変更可能。<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> でいつでも表示・非表示</td>
</tr>
<tr>
<td width="50%" valign="top"><b>タスク マネージャーの置き換え</b><br><a href="../docs-en/architecture/task-manager.md">Windows タスク マネージャーを置き換え</a>（説明は英語）、<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> で開けます。新しいタスクの実行とエクスプローラーの再起動にも対応。「新しいタスクの実行」では「実行する資格情報」を 5 種類から選べます。</td>
<td width="50%" valign="top"><b>外観と言語</b><br>Mica 背景と Windows のアクセント カラー、ライト・ダーク テーマに連動。15 言語を内蔵し、ファイルから<a href="../docs-en/guide/settings/language-plugins.md">言語プラグイン</a>を読み込めます。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>アプリ内更新</b><br>安定版とベータ版のチャネルで更新内容を確認できます。バックグラウンドでのダウンロードは再開可能で、配布元の自動選択と公式ミラー限定に対応します。</td>
<td width="50%" valign="top"><b>権限とプライバシー</b><br>標準ユーザー権限で全プロセスを表示。特権サービスと管理者としての起動は任意。利用状況のテレメトリや自動クラッシュ レポートは含まない（<a href="../PRIVACY.md#english">プライバシー ポリシー</a>は英語）</td>
</tr>
</table>

<sub>上記はイメージ アニメーションです。[公式サイト](https://argustask.com/ja/)でインタラクティブな画面を体験できます。</sub>

<a id="download"></a>

## 📦 ダウンロード

> [!IMPORTANT]
> v0.7.0 以前から更新する場合は、先に [v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2) を手動でダウンロードして実行してから最新版に更新してください。インストール版では v0.9.2 のインストールを完了し、一度起動してください。

最新版は [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) または[公式ダウンロード ページ](https://argustask.com/ja/download/)から取得できます。

公式ウェブサイトは [**argustask.com**](https://argustask.com/ja/) のみです。ほかのドメインや提携配布サイトはありません。

インストール版とポータブル版の違い、ダウンロードの検証、更新方法は [インストールと更新](../docs-en/start/install.md)（英語）を参照してください。

## 🔒 プライバシーポリシー

Argus はプロセス、ハードウェア、ネットワーク接続、リソース使用量のデータを端末内で処理します。設定、履歴、診断ログも端末内に保存します。利用状況の収集、広告追跡、クラッシュの自動報告は行いません。

自動更新、ドライバーのダウンロード、外部サービス、フィードバックに関するデータの取り扱いについては、[プライバシーポリシー](../PRIVACY.md#english)（[简体中文](../PRIVACY.md#简体中文)）をご覧ください。

<a id="system-requirements"></a>

## 💻 動作環境

- **OS**：Windows 10 22H2（ビルド 19045）以降、Windows 11 を含む。x64 および ARM64 に対応。
- **グラフィックス**：DirectX 11 に対応したグラフィックス デバイスとドライバー。

確認済みの Windows バージョン、機能差、権限要件は、[互換性の説明](../docs-en/guide/hardware-data.md#system-compatibility)（英語）を参照してください。

<a id="keyboard-shortcuts"></a>

## 🔑 キーボード ショートカット

| 操作 | キー |
| --- | --- |
| ページの切り替え | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| 次 / 前のページ | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| 検索 | <kbd>Ctrl</kbd>+<kbd>F</kbd> または <kbd>/</kbd> |
| 新しいタスクの実行 | <kbd>Ctrl</kbd>+<kbd>N</kbd>（テキスト入力中は無効） |
| 更新の一時停止 | プロセスまたはパフォーマンスのページで <kbd>Ctrl</kbd> を押し続けます。手動で一時停止していない場合は、キーを離すと更新が再開します。 |
| 詳細を開く | <kbd>Enter</kbd> |
| タスクの終了 | プロセスのページで <kbd>Alt</kbd>+<kbd>E</kbd> を押します。一覧にフォーカスがあるときは <kbd>Delete</kbd> も使えます。<kbd>Shift</kbd>+<kbd>Delete</kbd> では確認を省略します。 |
| ウィンドウの表示・非表示（グローバル） | 既定は <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> です。設定で[変更または無効化](../docs-en/guide/settings/shortcuts.md#global-shortcut)できます。 |

全一覧は **設定 → キーボード ショートカット → ショートカットを表示** から確認できます。詳しい操作は、[利用ガイド](../docs-en/guide/README.md#keyboard-controls)（英語）を参照してください。

<a id="documentation"></a>

## 📚 ドキュメント

詳細ドキュメントは英語です。[オンライン ドキュメント](https://argustask.com/en/docs/)では、安定版と開発版の説明を閲覧できます。

| ドキュメント | 内容 |
| --- | --- |
| [はじめに](../docs-en/start/quick-start.md) | クイック スタート、Argus の概要、インストールと更新、Windows タスク マネージャーとの比較 |
| [利用ガイド](../docs-en/guide/README.md) | 画面と操作、通知領域とショートカット、設定、ハードウェア データの取得元と制限 |
| [開発ガイド](../docs-en/development/README.md) | 環境とコマンド、ビルドとキャッシュ、性能の基準と測定方法 |
| [アーキテクチャ](../docs-en/architecture/README.md) | システム構成、データ フロー、技術構成、各モジュールの役割 |
| [設計](../docs-en/design/README.md) | 設計方針、グラフのアニメーション、ウィンドウの外観とマテリアル |
| [既知の問題](../docs-en/known-issues.md) | 現行バージョンの制限事項 |
| [開発予定に含まれない機能](../docs-en/not-planned.md) | 検討の結果、採用を見送った要望 |
| [更新履歴](../changelog/ja-JP.md) | 各バージョンの詳細な変更内容 |

<a id="community"></a>

## 💬 コミュニティ

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![公式 Discord サーバー](https://img.shields.io/badge/Discord-Argus-5865F2?logo=discord&logoColor=white)](https://discord.gg/DUJzvrTNDq) [![QQ グループ 1102367945](https://img.shields.io/badge/QQ-1102367945-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/vDZcqepGZU) [![Telegram チャンネル @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

使い方に関する質問は [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a) で受け付けています。[公式 Discord サーバー](https://discord.gg/DUJzvrTNDq)や中国語の QQ グループで、不具合の報告、機能の提案、利用者同士の交流ができます。Telegram チャンネルでは、新しいバージョンやプロジェクトの最新情報を配信しています。いずれも Argus の **バージョン情報**（**サーバーに参加**、**QQ グループに参加**、**チャンネルに参加**）からも開けます。

<a id="build-from-source"></a>

## 🔧 ソースからのビルド

必要な環境：

- Rust `stable-x86_64-pc-windows-msvc` または `stable-aarch64-pc-windows-msvc` ツールチェーン（1.100.0 以降）。
- Node.js 26.15.0 以降の 26.x、または 24.24.0 以降の 24.x LTS、および pnpm 12.30.1。
- Visual Studio Build Tools の「C++ によるデスクトップ開発」ワークロード。

リポジトリのルート ディレクトリで PowerShell から実行します。

```powershell
.\start.bat           # 開発モード：Rust とリソースの変更時に再ビルド・再起動。失敗時は既存のインスタンスを維持
.\start.bat build     # リリース ビルド：target\release\argus.exe を生成
```

コードのチェック、インストーラーの作成、キャッシュの削除は、[開発ガイド](../docs-en/development/README.md)（英語）を参照してください。

<a id="contributing"></a>

## 🤝 貢献

Issue や Pull Request を歓迎します。[貢献ガイド](../.github/contributing/CONTRIBUTING.ja.md)を確認してから参加してください。セキュリティ上の問題は、[セキュリティ ポリシー](../.github/SECURITY.md)（中国語）に従って非公開で報告してください。

<a id="roadmap"></a>

## 🧭 ロードマップ

公開済みの変更は[更新履歴](../changelog/ja-JP.md)に掲載しています。今後の計画は[ロードマップ](../docs-en/roadmap.md)（英語）、採用を見送った要望は[開発予定に含まれない機能](../docs-en/not-planned.md)（英語）をご覧ください。現在は次の 2 点に取り組んでいます。

- [ ] **ハードウェア センサーの拡充** — 公式 PawnIO ドライバーを利用して、一般向け機器の対応範囲を広げます。[対応ハードウェア](../docs-en/guide/hardware-support/supported.md)（英語）をご覧ください。
- [ ] **ショートカットの拡張**：左右の修飾キーの区別、修飾キーのみの組み合わせ、通常キー 2 つの組み合わせに対応。

<a id="acknowledgements"></a>

## 🙏 謝辞

Argus は次のオープンソース プロジェクトを利用しています。

| プロジェクト | 用途 |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | ネイティブなデスクトップ部品、ウィンドウ、表、グラフ |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows ネイティブ API の Rust バインディング |
| [Biome](https://biomejs.dev/)、[NSIS](https://nsis.sourceforge.io/) | 開発時のチェックと Windows 向けパッケージ作成 |
| [serde](https://serde.rs/)、[reqwest](https://github.com/seanmonstar/reqwest) などの Rust crate | シリアル化、ネットワーク通信などの基盤機能 |
| [PawnIO](https://pawnio.eu/)、[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 任意のカーネル センサーに使う署名済みドライバーとデータ収集モジュール |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core)、[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)、[GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU テーブルなど、CPU レジスター構成の参考資料 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)、[AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU テレメトリ インターフェース |

第三者コンポーネントとライセンス表記の全一覧は [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt) にあります。

[LINUX DO](https://linux.do/) コミュニティの支援に感謝します。

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-ja-dark.svg"><img src="../docs/images/supporters/bronyaicu-ja-light.svg" width="720" alt="プロジェクト支援 &amp; スペシャルサンクス：bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ GitHub Star の推移と掲載実績

Argus が日常の作業に役立った際は、GitHub で Star を付けていただけると、プロジェクトの支援や認知拡大につながります。

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Argus の GitHub Star 数の推移">
  </picture>
</a>

[GPUI Kit 公式のアプリ紹介](https://gpui-kit.com/apps/)で注目アプリに選ばれ、阮一峰（ルアン・イーフォン）氏の[『科技爱好者周刊』第 422 号](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html)（中国語）でも紹介されました。

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 ライセンス

Argus は、[GNU Affero General Public License](../LICENSE) バージョン 3、または任意のそれ以降のバージョン（`AGPL-3.0-or-later`）で公開する自由ソフトウェアです。

<div align="center">
<br>
<sub>Argus · Windows 用タスク マネージャー · © 2026 Argus contributors</sub>
</div>
