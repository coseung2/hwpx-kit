# hwpx-kit

한글(HWPX) 문서를 다루는 도구 모음입니다. 한글 프로그램에서 손으로 하던 점검·정리·문구 수정 같은 일을
명령줄에서 되풀이할 수 있게 만듭니다. 문서 읽기와 쪽 계산에는 [rhwp](https://github.com/edwardkim/rhwp)를 쓰고,
최종 확인은 PC에 설치된 한글 2022 자동화로 합니다.

## 도구

| 도구 | 하는 일 | 설치 |
|---|---|---|
| [exam-tidy](crates/exam-tidy/README.md) | 틀 파일 없이 기본·수능형 시험지와 정답지 생성, 기존 시험지 조판 점검·정리: 문항 블록화, 문항 간 여백 정규화, 그림 비율 복원, 쪽번호 겹침 정리, 수식 크기·글꼴 통일, 문구 바꾸기, LaTeX 수식으로 문단 만들기 | `npm install -g exam-tidy` |
| [report-tidy](crates/report-tidy/README.md) | 보고서 양식 정리: 제목 단계별 모양·내어쓰기, 장 쪽 나눔, 본문부터 쪽번호, 점선 탭 목차 | 직접 빌드 |

## 규칙 문서

- [시험지 수식·그림 표기 규칙](docs/equation-rules.md): 수식은 수식 개체로, 본문과 같은 크기로. 그림·사진은 인터넷에서 찾는 것이 우선.

## 저장소 구성

```
crates/
  hwpx-common/   공통 라이브러리: HWPX(zip) 입출력, OWPML 문자열 편집, 문구 바꾸기, rhwp·한글 렌더 확인,
                 LaTeX → 한컴 수식 변환, 수식 개체 만들기·크기 재기, 글+수식 문단 만들기
  hancom-security/ 한글 자동화 보안 승인 모듈(DLL) 소스
  exam-tidy/     시험지 정리 도구
  report-tidy/   보고서 양식 정리 도구
docs/            규칙 문서 (시험지 수식·그림, 보고서 양식 등)
assets/
  hancom-security/ 위 모듈을 x86·x64로 빌드한 DLL(실행 파일에 들어감, scripts/build-hancom-security.ps1이 만듦)
npm/
  exam-tidy/     npm 배포용 패키지(실행 파일은 scripts/pack-npm.ps1이 채움)
licenses/        실행 파일에 들어가는 rhwp·폰트·Rust 크레이트 라이선스 고지
scripts/         빌드·배포 스크립트, 줄넘김 맞추기, 자료 그림 카드 만들기(exam_cards.py)
```

새 도구는 `crates/<도구>`에 만들고 `hwpx-common`을 가져다 씁니다. npm으로 배포할 도구는 `npm/<도구>/`에
`package.json`과 실행 스크립트를 둡니다.

## 개발 흐름

- `main`: 배포된 상태. `develop`에서 PR로만 들어오고, `v<버전>` 태그를 붙이면 배포됩니다.
- `develop`: 다음 배포를 모으는 브랜치. 기능은 `feat/…`, 수정은 `fix/…` 브랜치에서 PR로 들어옵니다.
- 두 브랜치 모두 보호돼 있어 직접 푸시할 수 없고, CI(`check`)가 통과하고 리뷰 대화가 모두 해결돼야 머지됩니다.
- PR마다 [CodeRabbit](.coderabbit.yaml)이 한국어로 리뷰합니다.

| 워크플로 | 언제 | 하는 일 |
|---|---|---|
| [CI](.github/workflows/ci.yml) | `develop`·`main`으로 가는 PR, 두 브랜치 푸시 | 포맷·clippy·테스트·릴리스 빌드, 실행 파일을 아티팩트로 보관 |
| [Release](.github/workflows/release.yml) | `v*` 태그 푸시(main의 커밋) | 버전 확인, GitHub Release에 zip 첨부, `NPM_TOKEN`이 있으면 npm 배포 |

배포 순서: `Cargo.toml`·`npm/<도구>/package.json` 버전 올리기 → `develop`→`main` PR 머지 →
`git tag v<버전> origin/main` → `git push origin v<버전>`.

## 원칙

- 원본 문서는 덮어쓰지 않습니다. 결과는 늘 새 파일로 냅니다.
- 문서 XML을 통째로 다시 쓰지 않고 바꿀 부분만 고쳐, 한글이 만든 원래 구조를 최대한 보존합니다.
- 구성만 보고 "됐다"고 하지 않습니다. 쪽수와 겹침은 렌더(한글 우선, rhwp 보조)로 확인합니다.
- 한글 문서 원본과 결과물(시험지 등)은 저장소에 올리지 않습니다.
- 용지 크기처럼 결과 모양을 크게 바꾸는 설정은 기본값으로 정하지 않습니다. 에이전트는 사용자에게 먼저 묻습니다(`exam-tidy paper --size`).

## 요구 사항

- Windows x64 (npm 패키지 기준)
- 한글 2022 등 자동화를 지원하는 한글: 렌더 확인(`--hancom`, `hancom` 명령)을 쓸 때만 필요
- 직접 빌드: Rust 1.93 이상

```powershell
cargo build --release
```

## 한글 보안 알림

한글은 자동화로 파일을 열 때 보안 승인 모듈이 등록돼 있지 않으면 매번 보안 알림 창을 띄웁니다.
hwpx-kit 도구는 한글을 처음 쓸 때 이 모듈을 알아서 설치하므로 따로 할 일이 없습니다.

- 모듈은 이 저장소의 [crates/hancom-security](crates/hancom-security/src/lib.rs)로 만든 작은 DLL입니다.
  한컴 예제 모듈과 같이 한글이 묻는 모든 경로에 허용을 돌려줍니다.
- 실행 파일 안에 x86·x64 두 가지가 들어 있고, 자동화로 실행되는 한글(`Hwp.exe`)에 맞는 것을
  `%LOCALAPPDATA%\hwpx-kit\`에 풀어 `HKCU\Software\HNC\HwpAutomation\Modules`의 `FilePathCheckerModule` 값으로
  등록합니다. 현재 사용자 범위라 관리자 권한이 필요 없습니다.
- 다른 프로그램이 등록한 모듈이 이미 있으면 그대로 둡니다.
- 모듈 소스를 바꿨으면 `scripts/build-hancom-security.ps1`로 DLL을 다시 만들어 함께 커밋합니다
  (`rustup target add i686-pc-windows-msvc` 필요).
- 도구는 한글을 쓸 때마다 등록을 확인해, 값이 지워져 있으면 다시 등록합니다.
- 끄기: 환경 변수 `HWPX_KIT_NO_SECURITY_MODULE`(값은 아무거나)를 두면 등록하지 않습니다. 이때는 한글 보안 알림이 뜰 수 있습니다.
- 되돌리기(끈 상태에서): `reg delete HKCU\Software\HNC\HwpAutomation\Modules /v FilePathCheckerModule /f` 후
  `%LOCALAPPDATA%\hwpx-kit\` 폴더를 지웁니다. 다른 프로그램이 등록한 모듈이었다면 지우지 마세요.

## 라이선스

MIT. 실행 파일에 함께 들어가는 제3자 구성 요소의 고지는 [licenses/](licenses/)에 있습니다.
