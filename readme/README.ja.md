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

[機能](#features) · [比較](#comparison) · [ダウンロード](#download) · [ドキュメント](#documentation) · [コミュニティ](#community)

</div>

<br>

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
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-ja-dark.svg"><img src="../docs/images/features/processes-ja-light.svg" width="390" alt="プロセス ページでアプリ別表示からプロセス ツリーに切り替え、code を検索して Visual Studio Code と子プロセスに絞り込む"></picture><br><b>プロセス</b>：アプリ別、プロセス ツリー、一覧で表示。検索、並べ替え、ツリー全体の終了に対応。複数のプロセスを選択して、一括で終了したり優先度を変更したりできます。ハンドルやプロセスをリークしているとみられるプログラムには印が付きます。</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-ja-dark.svg"><img src="../docs/images/features/performance-ja-light.svg" width="390" alt="パフォーマンス ページに CPU の使用率、速度、温度、消費電力と、P コア・E コアごとのグラフが表示される"></picture><br><b>パフォーマンス</b>：CPU のコア別負荷、速度、温度、消費電力に加え、メモリ、ディスク（正常性と SMART 属性を含む）、ネットワーク、GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-ja-dark.svg"><img src="../docs/images/features/history-ja-light.svg" width="390" alt="履歴ページの期間の一覧で 3 日を選び、グラフ上の 2 つの時間帯を順にクリックすると、それぞれの時間帯で最もビジーなプロセスが下に表示される"></picture><br><b>履歴</b>：期間を選んでグラフ上の時刻をクリックすると、その時点で最もビジーなプロセスを表示</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-ja-dark.svg"><img src="../docs/images/features/files-ja-light.svg" width="390" alt="スプレッドシートをウィンドウにドロップすると、使用中の Excel とエクスプローラーがダイアログに表示され、その一方を終了する"></picture><br><b>ファイルの使用状況</b>：ファイルやフォルダーをウィンドウにドロップすると、使用中のプロセスを一覧表示</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-ja-dark.svg"><img src="../docs/images/features/rules-ja-light.svg" width="390" alt="HandBrake を右クリックして優先度を低に設定し、続けて効率モードを有効にする"></picture><br><b>右クリック メニュー</b>：優先度の設定、効率モードの有効化、起動のたびに適用するルールの追加</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-ja-dark.svg"><img src="../docs/images/features/ports-ja-light.svg" width="390" alt="接続ページで 8080 を検索し、ポートを待ち受けるプロセスと接続中のプロセスを見つけて接続を閉じる"></picture><br><b>接続とポート</b>：ポート番号で接続と関連プロセスを検索し、切断できます</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-ja-dark.svg"><img src="../docs/images/features/ai-ja-light.svg" width="806" alt="AI クライアントが昨日の午後に PC が重くなった理由を尋ね、MCP 経由で Argus のツールを 2 つ呼び出してから回答する。横の Argus の履歴ページでは 15:05–15:20 が示され、その間に最も負荷の高かったプロセスが表示される"></picture><br><b>AI アクセス</b>：このコンピューターの AI クライアントが MCP を通じて、プロセス、パフォーマンス、履歴、サービス、スタートアップ項目を読み取り専用で照会できます。既定ではオフです（<a href="../docs-en/guide/settings/ai-access.md">説明</a>は英語）</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>サービスとスタートアップ</b><br>サービスの開始・停止・削除とスタートアップの種類の変更、スタートアップ アプリの有効化・無効化・削除。スタートアップにはシステム以外のスケジュールされたタスクも表示され、場所で絞り込めます。</td>
<td width="50%" valign="top"><b>通知領域とモニター</b><br>通知領域のアイコンに CPU 使用率をリアルタイム表示。デスクトップ モニターとタスク バー モニターで読み取り値を常時表示。<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> でいつでも表示・非表示</td>
</tr>
<tr>
<td width="50%" valign="top"><b>タスク マネージャーの置き換え</b><br><a href="../docs-en/architecture/task-manager.md">Windows タスク マネージャーを置き換え</a>（説明は英語）、<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> で開けます。新しいタスクの実行とエクスプローラーの再起動にも対応。「新しいタスクの実行」では「実行する資格情報」を 5 種類から選べます。</td>
<td width="50%" valign="top"><b>外観と言語</b><br>Mica 背景。アクセント カラーとライト・ダーク テーマは Windows に連動。11 言語に対応</td>
</tr>
<tr>
<td width="50%" valign="top"><b>アプリ内更新</b><br>安定版とベータ版のチャネル、バックグラウンドでのダウンロード、アプリ内での更新内容の確認</td>
<td width="50%" valign="top"><b>権限とプライバシー</b><br>標準ユーザー権限で全プロセスを表示。特権サービスと管理者としての起動は任意。利用状況のテレメトリや自動クラッシュ レポートは含まない（<a href="../PRIVACY.md#english">プライバシー ポリシー</a>は英語）</td>
</tr>
</table>

<details>
<summary><b>AI クライアントに Argus を追加する</b></summary>

設定の **AI アクセス** グループで **AI クライアントを許可** をオンにしてから、次のいずれかの方法で追加します。

- **AI クライアントに任せる**：**AI クライアントに設定を任せる** カードの **指示をコピー** をクリックし、コマンドの実行やファイルの編集ができる AI クライアント（コーディング アシスタントなど）に送信します。クライアントが自身の MCP 構成に Argus を追加します。
- **手動で追加する**：**クライアントの設定** カードの **構成をコピー** をクリックし、AI クライアントの MCP 構成ファイルに統合します。内容は次の例のようになります。プログラムのパスはカードに表示されたものを使用してください。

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

AI クライアントはデータを読み取るだけで、プロセスの終了や設定の変更はできません。コマンド ライン、ウィンドウ タイトル、アカウント名、ネットワーク接続とアドレスは提供されません。AI クライアントは照会結果を利用中のモデル サービスに送信する場合があるため、オンにする前にそのクライアントのプライバシー規約を確認してください。詳しくは [AI アクセス](../docs-en/guide/settings/ai-access.md)（英語）を参照してください。

</details>

<sub>README の表示領域と画像形式の制約により、上記のデモはプログラムの画面をもとに簡略化して再描画したもので、表示しているプロセスとデータは例です。参考用であり、実際の画面と機能はプログラムを基準とします。[公式サイト](https://argustask.com/ja/)では、インストールせずにブラウザー上で画面を操作し、機能ガイドを体験できます。</sub>

<a id="download"></a>

## 📦 ダウンロード

最新版は [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) または[公式ダウンロード ページ](https://argustask.com/ja/download/)から取得できます。

インストール版とポータブル版の違い、ダウンロードの検証、更新方法は [インストールと更新](../docs-en/start/install.md)（英語）を参照してください。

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
| プロセスの検索 | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 更新の一時停止 | <kbd>Ctrl</kbd> を押している間は停止し、離すと再開（プロセス・パフォーマンス ページ） |
| 詳細を開く | <kbd>Enter</kbd> |
| タスクの終了 | <kbd>Alt</kbd>+<kbd>E</kbd> または <kbd>Delete</kbd>。<kbd>Shift</kbd>+<kbd>Delete</kbd> は確認を省略 |
| ウィンドウの表示・非表示（グローバル） | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

全一覧は **設定 → キーボード ショートカット → ショートカットを表示** から確認できます。詳しい操作は、[利用ガイド](../docs-en/guide/README.md)（英語）を参照してください。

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
| [更新履歴](../changelog/ja-JP.md) | 各バージョンの詳細な変更内容 |

<a id="community"></a>

## 💬 コミュニティ

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![QQ グループ 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Telegram チャンネル @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

使い方に関する質問は [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a) で受け付けています。中国語の QQ グループで、不具合の報告、機能の提案、利用者同士の交流ができます。Telegram チャンネルでは、新しいバージョンやプロジェクトの最新情報を配信しています。Argus の **バージョン情報 → QQ グループに参加**、**バージョン情報 → チャンネルに参加** からも開けます。

<a id="build-from-source"></a>

## 🔧 ソースからのビルド

必要な環境：

- Rust `stable-x86_64-pc-windows-msvc` または `stable-aarch64-pc-windows-msvc` ツールチェーン（1.100.0 以降）。
- Node.js 26.13.1 以降の 26.x、または 24.22.3 以降の 24.x LTS、および pnpm 12.26.0。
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

公開済みの変更は[更新履歴](../changelog/ja-JP.md)、今後の計画は[ロードマップ](../docs-en/roadmap.md)（英語）に掲載しています。現在の主な項目は次のとおりです。

- [ ] **ハードウェア センサーの拡充**：公式 PawnIO ドライバーを利用して、コンシューマー向けハードウェアの対応範囲を拡大。[現在の対応範囲](../docs-en/guide/hardware-data.md)（英語）を参照。
- [ ] **ショートカットの拡張**：左右の修飾キーの区別、修飾キーのみの組み合わせ、通常キー 2 つの組み合わせに対応。

<a id="code-signing-policy"></a>

## 🔐 コード署名ポリシー

無料のコード署名サービスは [SignPath.io](https://about.signpath.io/)、証明書は [SignPath Foundation](https://signpath.org/) から提供されています。

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

テスト署名は導入済みです。現在の正式リリースには Windows Authenticode 署名がありません。正式署名の有効化後は、このリポジトリのソースから GitHub Actions でビルドする Argus 本体、タスク マネージャー補助プログラム、アンインストーラー、インストーラーが対象になります。同梱する第三者のプログラムは元の署名を維持します。

- **コードの管理とレビュー**：[@Ray-lea](https://github.com/Ray-lea)。コードの保守と外部からの貢献のレビューを担当します。
- **署名の承認**：[@Ray-lea](https://github.com/Ray-lea)。正式署名のリクエストを毎回手動で承認します。
- **プライバシー ポリシー**：[English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文)。既定で有効な更新確認、プロキシへの切り替え、必要時の PawnIO ダウンロード、任意のフィードバック、第三者によるデータの取り扱いを説明しています。

アプリ内更新では、独立した Minisign リリース キーでインストーラーとバージョン番号を検証します。Windows Authenticode は実行ファイルの署名者を確認するための仕組みです。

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
