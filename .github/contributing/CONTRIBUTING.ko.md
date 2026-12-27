# 기여 가이드

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · [English](CONTRIBUTING.en.md) · [Español](CONTRIBUTING.es.md) · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · **한국어** · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

Argus에 관심을 가져 주셔서 감사합니다. Issue나 Pull Request를 제출하기 전에 이 문서를 먼저 읽어 주세요.

## 문제 제보

- Issue 템플릿은 버그 제보, 수치 이상, 하드웨어 지원, 기능 제안, 번역 문제로 나뉩니다. 사용 관련 질문은 [Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a)에 남겨 주세요. 하나의 Issue에는 하나의 문제 또는 요청만 작성합니다.
- 기능을 제안하기 전에 [계획에 없는 요청](../../docs/not-planned.md)(중국어)을 확인해 주세요.
- 버그 제보와 수치 이상 보고에는 진단 정보가 필요합니다. **앱 정보** 페이지에서 **진단 정보 복사**를 클릭해 붙여 넣어 주세요(버전, 실행 상태, 하드웨어, 디스플레이 설정 포함). Argus가 실행되지 않는 경우 Argus 전체 버전, Windows 버전, 설치 방식을 기재해 주세요.
- 버그 제보와 수치 이상 보고에는 진단 로그 첨부가 필수이며, 로그가 없는 Issue는 바로 닫힙니다. 진단 로그는 **앱 정보 → 로그 폴더 열기**에 있으며, 실행할 수 없는 경우 파일 탐색기 주소 표시줄에 `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics`를 입력하세요. 문제 발생 시점을 포함한 로그를 첨부하고 발생 시각과 시간대를 함께 적어 주세요. 시스템 전체 멈춤이나 블루스크린은 기존 로그를 사용하고, 양식을 채우기 위해 다시 재현하지 마세요.
- Argus에 하드웨어가 아직 지원되지 않는다고 표시되면 하드웨어 지원 템플릿을 사용해 주세요. **앱 정보 → 하드웨어 지원**에서 **보기**를 클릭한 다음 **보고서 복사**를 클릭해 붙여 넣습니다. 로그는 첨부하지 않아도 됩니다. 보고서 내용과 이후 절차는 [하드웨어 지원](../../docs/guide/hardware-support.md)(중국어)을 참고하세요. 지원 코드를 직접 작성하기 전에 [새 하드웨어 지원](../../docs/development/hardware-support.md)(중국어)을 읽어 주세요.
- 보안 취약점은 공개적으로 제보하지 말고 [보안 정책](../SECURITY.md)(중국어)에 따라 비공개로 보고해 주세요.

## 번역 기여하기

Argus의 기본 제공 표시 언어는 최대 15개이며 현재 15개를 모두 지원합니다. 다른 언어의 번역은 `.argusplugin` 파일로 만들어 [Language Plugins 게시판](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins)에 공유해 주세요. 게시 및 업데이트 방법은 [영어와 중국어로 작성된 고정 안내문](https://github.com/Ray-lea/Argus/discussions/913)을 참고하세요.

기존 번역을 개선하려면 **Translation issue** 템플릿으로 제보하거나 `locales/`를 수정한 Pull Request를 제출해 주세요.

## Pull Request

- 큰 변경(새 기능, 아키텍처 조정, 새 의존성 추가)은 먼저 [계획에 없는 요청](../../docs/not-planned.md)(중국어)을 확인한 뒤 Issue를 열어 방향을 논의해 주세요.
- 하나의 Pull Request는 한 가지 작업만 다룹니다.
- 관리자 권한이나 커널 드라이버가 필요한 기능은 먼저 Issue에서 필요성과 보안 경계를 설명해 주세요.

> [!IMPORTANT]
> 프런트엔드 UI에 영향을 주는 Pull Request는 충분히 검증하고 스크린샷과 화면 녹화를 첨부해야 하며, 대규모 UI 개편일수록 빠짐없이 제공해야 합니다. 모든 UI 디자인은 현대적인 UI 표준을 충족하고 기존 앱 내 디자인과 일관되어야 합니다. 원칙은 [디자인 원칙](../../docs/design/README.md)(중국어)을 참고하세요. 품질이 부족한 프런트엔드 디자인 기여는 받지 않으며, 위 요건을 충족하지 않는 Pull Request는 바로 닫힙니다.

### PR 설명

- [PR 템플릿](../pull_request_template.md)에 따라 변경 개요, 이유, 접근 방식, 세부 내역, 영향, 검증을 작성하고 참고 자료, 새 기능, 최적화 개요는 필요에 따라 채워 주세요. 본문은 중국어 또는 영어로 작성할 수 있으며 단순한 변경은 간결하게 유지합니다.
- 새 기능은 진입점, 사용 단계, 기본 상태, 적용 범위, 동작 결과를 설명하며, 데이터가 없거나 동작할 수 없거나 이미 목표 상태인 경우도 포함합니다. 설정, 기록 형식, IPC, 권한이 바뀌는 경우 호환성과 업그레이드 영향을 기재하고, 다른 PR에 의존하는 경우 병합 순서와 독립 변경 비교 링크를 제공해 주세요.
- UI 변경에는 변경 후 실제 실행 화면의 스크린샷(레이아웃, 스타일, 문구, 상호작용, 표시 오류 수정 포함)을 반드시 첨부해야 합니다. 기존 UI 조정에는 변경 전후 비교 첨부를 권장하며, 상호작용·애니메이션·스크롤 변경이나 대규모 UI 개편에는 화면 녹화 또는 연속 프레임을 함께 첨부해야 합니다. 이미지는 PR 본문에 업로드하거나 삽입하고 페이지 상태, 언어, 테마, 창 크기, 배율을 명시하며 모의 데이터를 사용한 경우 표기해 주세요. 관련 창이나 영역만 캡처하며 방법은 [스크린샷 및 녹화](../../docs/development/gpui/verification.md#截图与录制)(중국어)를 참고하세요.
- 검증 기록에는 커밋 또는 빌드 버전, 환경, 데이터 출처, 절차 또는 명령, 예상 결과와 실제 결과, 다루지 못한 시나리오와 이유를 포함합니다. `main` 브랜치에 기존 실패가 있는 경우 기준 커밋과 동일 환경·동일 명령의 비교 결과를 첨부하세요. 후속 커밋으로 동작이 바뀌면 설명, 스크린샷, 검증 결과도 함께 갱신해 주세요.

### 개발 환경

요구 사항, 자주 쓰는 명령, 검증 방법은 [개발 가이드](../../docs/development/README.md)(중국어), 코드 구조는 [아키텍처](../../docs/architecture/README.md)(중국어)를 참고하세요.

### 제출 전 확인

- 변경 영향 범위에 맞춰 로컬 검증을 수행합니다. 문서는 [문서 작성 규칙](../../docs/development/docs-style.md)(중국어)에 따라 작성하고 `pnpm docs:lint` 실행 및 변경 내용·사실 확인을 진행합니다. 주석은 변경 내용과 사실을 확인하고, 번역 문구는 형식을 확인한 뒤 `pnpm i18n`을 실행합니다. Rust 및 스크립트 변경은 관련 테스트와 필요한 컴파일 검사를 실행하고, UI 변경은 실제 화면과 상호작용을 확인합니다.
- 정식 릴리스 전이나 공개 인터페이스, 데이터 형식, 의존성, 빌드 체인 등 부분 검증으로 덮기 어려운 광범위한 변경에는 전체 `start.bat check`(Biome, 문서 검사, 번역 검사, 생성 코드 검사, 스크립트 테스트, rustfmt, Clippy(`-D warnings`), Rust 테스트)를 실행하세요. PR의 GitHub Actions에서는 전체 검사와 함께 커밋 메시지, 의존성 취약점, 서드파티 라이선스 고지도 검사합니다.
- 샘플링, 렌더링, 애니메이션, 캐시, 스케줄링 등 지속적인 오버헤드에 영향을 주는 변경은 [성능 기준 및 측정](../../docs/development/performance.md)(중국어)에 따라 비교 데이터와 측정 조건을 제공하세요. 정적 레이아웃과 문구 변경은 해당 화면을 확인합니다. 끊김과 성능 저하는 버그로 취급합니다.
- 동작이 바뀌는 경우(단축키, 설정 항목, 기본값, 모듈 책임) 관련 문서와 영향을 받는 웹사이트 데모를 함께 업데이트하세요. 의존성이 변경되면 `node scripts/notices.mjs`를 실행하고 갱신된 `THIRD-PARTY-NOTICES.txt`를 커밋하세요.

### 커밋 메시지

커밋 메시지와 Pull Request 제목은 모두 [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) 규칙을 따라 `<type>(<scope>): <설명>` 형식으로 작성해야 합니다. Pull Request에서 자동으로 검사되며, 로컬에서는 다음 명령을 실행할 수 있습니다.

```bash
pnpm commitlint origin/main..HEAD
```

사용 가능한 type, scope 및 예시는 [커밋 및 릴리스](../../docs/development/release.md#提交信息)(중국어)를 참고하세요.

### 코드 규칙

- UI 문구는 중국어 문어체를 기준으로 하며, 추가·수정된 문구는 지원하는 모든 언어에 동기화하고 [다국어 가이드 및 용어집](../../docs/development/i18n.md)(중국어)을 따릅니다. 코드 주석은 영어로 작성합니다.
- 수집 계층은 WMI 없이 NT 네이티브 API와 Win32 API만 사용하며, 표준 사용자 권한에서도 정상 동작해야 합니다.
- 텍스트 파일은 LF 줄바꿈을, `.bat` 파일은 CRLF를 사용합니다.

## AI 보조 기여

AI의 도움을 받아 작성한 Issue와 Pull Request는 본문에 AI 보조 작성 사실을 명시하고 사용한 정확한 모델명과 버전을 기재해야 합니다. 본문 정리든 코드·문서 작성이든 단순히 "AI"나 도구 이름만 적지 말고 구체적인 모델명과 버전 번호를 명시해 주세요.

맥락이나 사람의 검토, 구체적인 상황에 대한 명확한 설명 없이 AI만으로 생성된 Issue는 바로 닫힙니다.

## 라이선스

이 저장소에 제출되는 기여는 프로젝트와 동일한 [GNU Affero General Public License v3.0 이상](../../LICENSE)(`AGPL-3.0-or-later`)으로 라이선스됩니다.
