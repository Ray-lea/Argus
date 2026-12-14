<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Argus 로고">

# Argus

**빠르고 현대적이며 다양한 정보를 한눈에 보여 주는 Windows 작업 관리자**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="README.en.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-inactive-dark.svg"><img src="../docs/images/languages/en-inactive-light.svg" alt="English" height="32"></picture></a>
  <a href="README.es.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-inactive-dark.svg"><img src="../docs/images/languages/es-inactive-light.svg" alt="Español" height="32"></picture></a>
  <a href="README.de.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-inactive-dark.svg"><img src="../docs/images/languages/de-inactive-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="README.ja.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-inactive-dark.svg"><img src="../docs/images/languages/ja-inactive-light.svg" alt="日本語" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ko-active-dark.svg"><img src="../docs/images/languages/ko-active-light.svg" alt="한국어" height="32"></picture></a>
  <br>
  <a href="README.fr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-inactive-dark.svg"><img src="../docs/images/languages/fr-inactive-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/ko/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/ko-dark.svg"><img src="../docs/images/website/ko-light.svg" alt="공식 웹 사이트 및 라이브 데모"></picture></a>

[![최신 버전](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases=&sort=semver&label=%EC%B5%9C%EC%8B%A0+%EB%B2%84%EC%A0%84&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![다운로드](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=%EB%8B%A4%EC%9A%B4%EB%A1%9C%EB%93%9C&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![플랫폼](https://img.shields.io/static/v1?label=%ED%94%8C%EB%9E%AB%ED%8F%BC&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![라이선스](https://img.shields.io/static/v1?label=%EB%9D%BC%EC%9D%B4%EC%84%A0%EC%8A%A4&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[주요 기능](#features) · [비교](#comparison) · [다운로드](#download) · [문서](#documentation) · [커뮤니티](#community)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="앱을 이름순으로 정렬한 Argus 프로세스 페이지. 각 프로세스의 리소스 사용량과 최근 1분간의 CPU, 메모리, 디스크, 네트워크, GPU 그래프를 표시합니다.">
</picture>

<sub>미리 보기 이미지는 영어 인터페이스입니다.</sub>

<br>

Argus는 Rust에서 Windows 네이티브 API를 직접 호출하고 GPUI Kit 네이티브 구성 요소로 인터페이스를 그립니다. 그래프 곡선은 디스플레이 주사율에 맞춰 끊김 없이 흐릅니다. 프로젝트 이름은 그리스 신화에 등장하는 눈이 백 개 달린 거인 아르고스 판옵테스(Argus Panoptes)에서 따왔습니다.

<a id="comparison"></a>

## ⚡ Windows 작업 관리자와 비교

| | Argus | Windows 작업 관리자 |
| --- | --- | --- |
| 페이지 전환과 정렬 | 28–52 ms | 127–871 ms |
| 콜드 스타트 | 739 ms | 2970 ms |
| 리소스 사용 기록 | 기본 30일 보관, 지난 임의 시점에 가장 바빴던 프로세스 확인 | 성능 그래프는 최근 60초만 표시 |
| 하드웨어 측정값 | CPU 온도(커널 센서 필요)와 소비 전력, 디스크 상태와 SMART 특성 | CPU 온도와 디스크 상태 미표시 |
| 문제 해결 | 파일 사용 확인, 연결 및 포트, 리소스 누수 알림 | 없음, 연결과 파일 핸들은 리소스 모니터에서 확인 |

시간은 유휴 PC에서 클릭(콜드 스타트는 프로그램 시작)부터 대상 화면이 창에 모두 표시될 때까지 측정한 중앙값입니다. 부하가 높은 PC에서는 차이가 더 커져, Windows 작업 관리자의 정렬은 2.5초가 걸리지만 Argus는 여전히 100 ms 미만입니다. 전체 비교와 측정 조건은 [Windows 작업 관리자와의 비교](../docs-en/start/comparison.md)(영어)를 참고하세요.

<a id="features"></a>

## ✨ 주요 기능

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-ko-dark.svg"><img src="../docs/images/features/processes-ko-light.svg" width="390" alt="프로세스 페이지에서 앱별 보기를 프로세스 트리로 전환한 뒤 code를 검색해 Visual Studio Code와 자식 프로세스만 남깁니다"></picture><br><b>프로세스</b>: 앱별, 프로세스 트리 또는 목록으로 보기, 검색·정렬 및 프로세스 트리 전체 끝내기 지원. 여러 프로세스를 선택해 한꺼번에 끝내거나 우선 순위를 변경할 수 있습니다. 핸들이나 프로세스 누수가 의심되는 프로그램은 따로 표시됩니다.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-ko-dark.svg"><img src="../docs/images/features/performance-ko-light.svg" width="390" alt="성능 페이지에서 CPU 사용률, 속도, 온도, 소비 전력과 각 P 코어 및 E 코어별 그래프를 표시합니다"></picture><br><b>성능</b>: CPU 코어별 부하, 클럭, 온도, 소비 전력과 메모리, 디스크(상태 및 SMART 특성 포함), 네트워크, GPU 모니터링</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-ko-dark.svg"><img src="../docs/images/features/history-ko-light.svg" width="390" alt="기록 페이지의 시간 범위 목록에서 3일을 선택한 뒤 그래프 위의 두 구간을 차례로 클릭해 각 구간에서 가장 바빴던 프로세스를 아래에 표시합니다"></picture><br><b>기록 조회</b>: 시간 범위를 고른 뒤 그래프의 원하는 시점을 클릭해 당시 리소스를 가장 많이 사용한 프로세스 확인</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-ko-dark.svg"><img src="../docs/images/features/files-ko-light.svg" width="390" alt="스프레드시트 파일을 창에 끌어다 놓으면 Excel과 Windows 탐색기가 사용 중임을 대화 상자에 표시하고 그중 하나를 끝냅니다"></picture><br><b>파일 사용 확인</b>: 파일이나 폴더를 창에 끌어다 놓아 해당 경로를 사용 중인 프로세스 조회</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-ko-dark.svg"><img src="../docs/images/features/rules-ko-light.svg" width="390" alt="HandBrake를 오른쪽 클릭해 우선 순위를 낮음으로 설정한 뒤 효율성 모드를 켭니다"></picture><br><b>바로 가기 메뉴</b>: 우선 순위 설정, 효율성 모드 켜기, 시작할 때마다 자동 적용되는 규칙 추가</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-ko-dark.svg"><img src="../docs/images/features/ports-ko-light.svg" width="390" alt="연결 페이지에서 8080을 검색해 포트를 수신 대기 중인 프로세스와 연결된 프로세스를 찾고 연결을 끊습니다"></picture><br><b>연결 및 포트</b>: 포트 번호로 연결과 소유 프로세스를 찾고 바로 연결 끊기</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-ko-dark.svg"><img src="../docs/images/features/ai-ko-light.svg" width="806" alt="AI 클라이언트가 어제 오후에 PC가 느려진 이유를 묻고, MCP로 Argus 도구 두 개를 호출한 뒤 답합니다. 옆의 Argus 기록 페이지는 15:05–15:20 구간을 표시하고 그 시간에 가장 바빴던 프로세스를 보여 줍니다"></picture><br><b>AI 액세스</b>: 이 컴퓨터의 AI 클라이언트가 MCP를 통해 프로세스, 성능, 기록, 서비스, 시작 프로그램을 읽기 전용으로 조회할 수 있으며, 기본값은 꺼짐입니다(<a href="../docs-en/guide/settings/ai-access.md">사용 설명</a>, 영어)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>서비스 및 시작 프로그램</b><br>서비스 시작·중지·삭제 및 시작 유형 변경, 시작 프로그램 사용·사용 안 함·삭제. 시작 프로그램에는 시스템 작업을 제외한 예약 작업도 표시되며 위치별로 필터링할 수 있습니다.</td>
<td width="50%" valign="top"><b>시스템 트레이 및 모니터</b><br>트레이 아이콘에 실시간 CPU 사용률을 표시하고 데스크톱·작업 표시줄 모니터에 측정값을 상시 표시. <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd>로 언제든 창 표시·숨기기</td>
</tr>
<tr>
<td width="50%" valign="top"><b>작업 관리자 대체</b><br><a href="../docs-en/architecture/task-manager.md">Windows 작업 관리자 대체</a>(문서는 영어) 후 <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>로 열기, 새 작업 실행 및 Windows 탐색기 다시 시작. ‘새 작업 실행’에서 다섯 가지 실행 계정 옵션 중 하나를 선택할 수 있습니다.</td>
<td width="50%" valign="top"><b>모양 및 언어</b><br>Mica 배경, 시스템 강조색과 밝은·어두운 테마 연동, 11개 인터페이스 언어 지원</td>
</tr>
<tr>
<td width="50%" valign="top"><b>앱 내 업데이트</b><br>안정 버전과 베타 채널, 백그라운드 다운로드, 앱 내 업데이트 내역 확인</td>
<td width="50%" valign="top"><b>권한과 개인 정보</b><br>표준 사용자 권한으로 모든 프로세스 확인 가능, 특권 서비스와 관리자 권한 실행은 선택 사항. 사용 원격 분석과 자동 충돌 보고 없음(<a href="../PRIVACY.md#english">개인정보 처리방침</a>, 영어)</td>
</tr>
</table>

<details>
<summary><b>AI 클라이언트에 Argus 추가하기</b></summary>

설정의 **AI 액세스** 그룹에서 **AI 클라이언트 허용**을 켠 다음, 다음 중 한 가지 방법으로 추가합니다.

- **AI 클라이언트에 맡기기**: **AI 클라이언트에 설정 맡기기** 카드에서 **지시문 복사**를 클릭해 명령을 실행하거나 파일을 편집할 수 있는 AI 클라이언트(예: 코딩 도우미)에 보내면, 클라이언트가 자체 MCP 구성에 Argus를 추가합니다.
- **직접 추가하기**: **클라이언트 설정** 카드에서 **구성 복사**를 클릭해 AI 클라이언트의 MCP 구성 파일에 병합합니다. 내용은 아래 예와 비슷하며, 프로그램 경로는 카드에 표시된 경로를 사용합니다.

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

AI 클라이언트는 데이터를 읽기만 할 수 있으며 프로세스를 끝내거나 설정을 변경할 수 없습니다. 명령줄, 창 제목, 계정 이름, 네트워크 연결과 주소는 제공되지 않습니다. AI 클라이언트가 조회 결과를 사용하는 모델 서비스로 보낼 수 있으므로, 켜기 전에 해당 클라이언트의 개인정보 처리 방침을 확인하세요. 자세한 내용은 [AI 액세스](../docs-en/guide/settings/ai-access.md)(영어)를 참고하세요.

</details>

<sub>README의 공간과 이미지 형식 제약으로 인해 위 데모는 프로그램 화면을 바탕으로 단순화해 다시 그린 예시이며, 표시된 프로세스와 데이터는 참고용 가상 값입니다. 실제 화면과 기능은 프로그램을 기준으로 합니다. [공식 웹 사이트](https://argustask.com/ko/)에서 설치 없이 브라우저로 인터페이스를 직접 조작하고 기능 둘러보기를 체험할 수 있습니다.</sub>

<a id="download"></a>

## 📦 다운로드

최신 버전은 [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) 또는 [공식 다운로드 페이지](https://argustask.com/ko/download/)에서 받을 수 있습니다.

설치 버전과 포터블 버전의 차이, 다운로드 확인 및 업데이트 방법은 [설치 및 업데이트](../docs-en/start/install.md)(영어)를 참고하세요.

<a id="system-requirements"></a>

## 💻 시스템 요구 사항

- **운영 체제**: Windows 10 22H2(빌드 19045) 이상 및 Windows 11, x64 및 ARM64 아키텍처 지원
- **그래픽**: DirectX 11을 지원하는 그래픽 장치 및 드라이버

검증된 Windows 버전, 기능 차이와 권한 요구 사항은 [호환 범위](../docs-en/guide/hardware-data.md#system-compatibility)(영어)를 참고하세요.

<a id="keyboard-shortcuts"></a>

## 🔑 바로 가기 키

| 작업 | 키 |
| --- | --- |
| 페이지 전환 | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| 다음 / 이전 페이지 | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| 프로세스 검색 | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 새로 고침 일시 중지 | <kbd>Ctrl</kbd> 키를 누르는 동안 일시 중지, 떼면 재개(프로세스·성능 페이지) |
| 세부 정보 열기 | <kbd>Enter</kbd> |
| 작업 끝내기 | <kbd>Alt</kbd>+<kbd>E</kbd> 또는 <kbd>Delete</kbd>(<kbd>Shift</kbd>+<kbd>Delete</kbd>는 확인 생략) |
| 창 표시 또는 숨기기(전역) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

전체 목록은 **설정 → 바로 가기 키 → 바로 가기 키 보기**에서 확인할 수 있으며, 자세한 조작 방법은 [사용 가이드](../docs-en/guide/README.md)(영어)를 참고하세요.

<a id="documentation"></a>

## 📚 문서

상세 문서는 영어로 작성되어 있으며, [온라인 문서](https://argustask.com/en/docs/)에서 안정 버전과 개발 버전 문서를 볼 수 있습니다.

| 문서 | 내용 요약 |
| --- | --- |
| [시작하기](../docs-en/start/quick-start.md) | 빠른 시작, Argus 소개, 설치 및 업데이트, Windows 작업 관리자와의 비교 |
| [사용 가이드](../docs-en/guide/README.md) | 화면과 조작, 트레이 상주와 바로 가기 키, 설정 안내, 하드웨어 데이터 출처와 제한 |
| [개발 가이드](../docs-en/development/README.md) | 개발 환경과 명령, 빌드와 캐시 구조, 성능 기준선과 측정 방법 |
| [아키텍처](../docs-en/architecture/README.md) | 시스템 계층과 데이터 흐름, 기술 스택 선택, 모듈별 역할 |
| [디자인](../docs-en/design/README.md) | 디자인 원칙, 그래프 애니메이션 구현, 창 모양과 재질 |
| [알려진 문제](../docs-en/known-issues.md) | 현재 버전의 알려진 제한 사항 |
| [업데이트 기록](../changelog/ko-KR.md) | 버전별 상세 변경 사항 |

<a id="community"></a>

## 💬 커뮤니티

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![QQ 그룹 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Telegram 채널 @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

사용 방법에 관한 질문은 [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a)에서 할 수 있습니다. 중국어 QQ 그룹에서 문제를 제보하거나 기능을 제안하고 사용 경험을 나눌 수 있으며, Telegram 채널에서 새 버전과 프로젝트 소식을 받아 볼 수 있습니다. 앱 안의 **앱 정보 → QQ 그룹 참여** 또는 **앱 정보 → 채널 참여**에서도 열 수 있습니다.

<a id="build-from-source"></a>

## 🔧 소스에서 빌드

빌드 전 준비할 환경:

- Rust `stable-x86_64-pc-windows-msvc` 또는 `stable-aarch64-pc-windows-msvc` 툴체인(1.100.0 이상)
- Node.js 26.13.1 이상의 26.x(또는 24.22.3 이상의 24.x LTS) 및 pnpm 12.26.0
- Visual Studio Build Tools(‘C++를 사용한 데스크톱 개발’ 워크로드 선택)

저장소 루트 디렉터리에서 PowerShell로 실행합니다.

```powershell
.\start.bat           # 개발 모드: Rust와 리소스 변경 시 자동 빌드·재시작, 빌드 실패 시 기존 인스턴스 유지
.\start.bat build     # 릴리스 빌드: target\release\argus.exe 생성
```

코드 검사, 설치 프로그램 패키징, 캐시 정리 등 자세한 명령은 [개발 가이드](../docs-en/development/README.md)(영어)를 참고하세요.

<a id="contributing"></a>

## 🤝 기여하기

이슈 제보와 Pull Request를 환영합니다. 참여하기 전에 [기여 가이드](../.github/contributing/CONTRIBUTING.ko.md)를 먼저 읽어 주세요. 보안 취약점은 [보안 정책](../.github/SECURITY.md)(중국어)에 따라 비공개로 제보해 주세요.

<a id="roadmap"></a>

## 🧭 로드맵

출시된 변경 사항은 [업데이트 기록](../changelog/ko-KR.md)에서, 향후 계획은 [로드맵](../docs-en/roadmap.md)(영어)에서 확인할 수 있습니다. 현재 주요 계획은 다음과 같습니다.

- [ ] **하드웨어 센서 확장**: 공식 PawnIO 드라이버를 바탕으로 일반 소비자용 하드웨어의 센서 지원 범위 확대([현재 지원 범위](../docs-en/guide/hardware-data.md)(영어) 참고)
- [ ] **바로 가기 키 확장**: 왼쪽·오른쪽 보조 키 구분, 보조 키만으로 이루어진 조합 또는 일반 키 두 개 조합 지원

<a id="code-signing-policy"></a>

## 🔐 코드 서명 정책 (Code signing policy)

무료 코드 서명 서비스는 [SignPath.io](https://about.signpath.io/)에서, 코드 서명 인증서는 [SignPath Foundation](https://signpath.org/)에서 제공합니다.

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

테스트 서명은 연동되어 있으며, 현재 정식 릴리스는 Windows Authenticode 서명 없이 배포됩니다. 정식 서명이 활성화된 뒤에는 이 저장소 소스에서 GitHub Actions로 빌드하는 Argus 기본 프로그램, 작업 관리자 보조 프로그램, 제거 프로그램, 설치 프로그램이 서명 대상이 되며, 함께 포함되는 타사 프로그램은 원래 서명을 유지합니다.

- **코드 관리 및 리뷰(Committers and reviewers)**: [@Ray-lea](https://github.com/Ray-lea), 코드 유지 보수와 외부 기여 리뷰를 담당합니다.
- **서명 승인(Approvers)**: [@Ray-lea](https://github.com/Ray-lea), 모든 정식 서명 요청을 직접 검토하고 승인합니다.
- **개인정보 처리방침(Privacy policy)**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). 기본으로 켜져 있는 업데이트 확인, 프록시 대체 연결, 필요 시 PawnIO 다운로드, 사용자 피드백 제출 및 타사 서비스의 데이터 처리를 설명합니다.

앱 내 업데이트는 별도의 Minisign 배포 키로 설치 패키지와 버전 번호를 검증하며, Windows Authenticode는 실행 파일의 서명자를 확인하는 데 사용됩니다.

<a id="acknowledgements"></a>

## 🙏 감사의 글

Argus는 다음 오픈 소스 프로젝트를 바탕으로 만들어졌습니다.

| 프로젝트 | 용도 |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | 네이티브 데스크톱 구성 요소, 창, 표, 그래프 |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows 네이티브 API용 Rust 바인딩 |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | 개발 검사 및 Windows 패키징 |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) 등 Rust crate | 직렬화, 네트워크 요청 등 기반 기능 |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 선택 사항인 커널 센서에 사용하는 서명된 드라이버와 수집 모듈 |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU 테이블 등 CPU 레지스터 구조 참고 자료 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU 텔레메트리 인터페이스 |

모든 타사 구성 요소와 라이선스 고지는 [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt)에 있습니다.

[LINUX DO](https://linux.do/) 커뮤니티의 지원에 감사드립니다.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-ko-dark.svg"><img src="../docs/images/supporters/bronyaicu-ko-light.svg" width="720" alt="프로젝트 후원 &amp; 특별 감사: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ Star 추이와 소개 이력

일상적인 작업에 Argus가 도움이 된다면 GitHub에서 Star를 눌러 응원해 주세요. 프로젝트를 직접 후원하고 더 많은 사용자에게 알리는 데 큰 도움이 됩니다.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Argus의 GitHub Star 추이">
  </picture>
</a>

[GPUI Kit 공식 추천 앱](https://gpui-kit.com/apps/)으로 선정되었으며, 루안이펑(阮一峰)의 [《科技爱好者周刊》 제422호](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html)(중국어)에도 소개되었습니다.

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 라이선스

Argus는 자유 소프트웨어이며, [GNU Affero General Public License](../LICENSE) 제3판 또는 이후 버전(`AGPL-3.0-or-later`)에 따라 배포됩니다.

<div align="center">
<br>
<sub>Argus · Windows 작업 관리자 · © 2026 Argus contributors</sub>
</div>
