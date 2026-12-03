# hwpx-kit

한글(HWPX) 문서를 다루는 도구 모음입니다. 한글 프로그램에서 손으로 하던 점검·정리·문구 수정 같은 일을
명령줄에서 되풀이할 수 있게 만듭니다. 문서 읽기와 쪽 계산에는 [rhwp](https://github.com/edwardkim/rhwp)를 쓰고,
최종 확인은 PC에 설치된 한글 2022 자동화로 합니다.

## 도구

| 도구 | 하는 일 | 설치 |
|---|---|---|
| [exam-tidy](crates/exam-tidy/README.md) | 시험지 조판 점검·정리: 문항 블록화, 문항 간 여백 정규화, 그림 비율 복원, 쪽번호 겹침 정리, 수식 크기·글꼴 통일, 문구 바꾸기, LaTeX 수식으로 문단 만들기 | `npm install -g exam-tidy` |

## 규칙 문서

- [시험지 수식·그림 표기 규칙](docs/equation-rules.md): 수식은 수식 개체로, 본문과 같은 크기로. 그림·사진은 인터넷에서 찾는 것이 우선.

## 저장소 구성

```
crates/
  hwpx-common/   공통 라이브러리: HWPX(zip) 입출력, OWPML 문자열 편집, 문구 바꾸기, rhwp·한글 렌더 확인,
                 LaTeX → 한컴 수식 변환, 수식 개체 만들기·크기 재기, 글+수식 문단 만들기
docs/            규칙 문서
  exam-tidy/     시험지 정리 도구
npm/
  exam-tidy/     npm 배포용 패키지(실행 파일은 scripts/pack-npm.ps1이 채움)
licenses/        실행 파일에 들어가는 rhwp·폰트·Rust 크레이트 라이선스 고지
scripts/         빌드·배포 스크립트
```

새 도구는 `crates/<도구>`에 만들고 `hwpx-common`을 가져다 씁니다. npm으로 배포할 도구는 `npm/<도구>/`에
`package.json`과 실행 스크립트를 둡니다.

## 원칙

- 원본 문서는 덮어쓰지 않습니다. 결과는 늘 새 파일로 냅니다.
- 문서 XML을 통째로 다시 쓰지 않고 바꿀 부분만 고쳐, 한글이 만든 원래 구조를 최대한 보존합니다.
- 구성만 보고 "됐다"고 하지 않습니다. 쪽수와 겹침은 렌더(한글 우선, rhwp 보조)로 확인합니다.
- 한글 문서 원본과 결과물(시험지 등)은 저장소에 올리지 않습니다.

## 요구 사항

- Windows x64 (npm 패키지 기준)
- 한글 2022 등 자동화를 지원하는 한글: 렌더 확인(`--hancom`, `hancom` 명령)을 쓸 때만 필요
- 직접 빌드: Rust 1.93 이상

```powershell
cargo build --release
```

## 라이선스

MIT. 실행 파일에 함께 들어가는 제3자 구성 요소의 고지는 [licenses/](licenses/)에 있습니다.
