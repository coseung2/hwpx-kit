# hwpx-kit 작업 안내

- 이 프로젝트에서 새 문제지·시험지·학습지를 요청받으면 (예: ‘초등학교 5학년 조선전기 역사 20문제 만들어줘’, ‘이 지도서 범위 문제 20개 만들어줘’) 프로젝트 스킬 [`hwpx-worksheet`](.claude/skills/hwpx-worksheet/SKILL.md)의 흐름으로 HWPX를 만든다. 양식은 쓰임새에 따라 기본(`plain`)과 수능형(`suneung`) 가운데 고르며 과목을 가리지 않는다. 별도 양식 파일은 요구하지 않고, 지도서는 문항의 근거로만 사용한다.
- `exam-tidy`는 에이전트의 한글 문서 작성·검증 도구다. 첨부 읽기, 출제 범위 판단, 내용 작성은 에이전트가 하고, CLI에는 준비된 문항 명세만 넘긴다. 원본 문서 파싱·OCR·자연어 출제 기능을 CLI에 넣지 않는다.
- 한글 문서를 만들거나 고친 뒤에는 한두 글자 낱말이 혼자 다음 줄(또는 다음 쪽)로 넘어간 문단이 없는지 확인하고, 있으면 그 문단 자간을 줄여 맞춘다. 기준과 방법은 [`docs/line-break-rules.md`](docs/line-break-rules.md), 도구는 `scripts/tighten_orphans.py`.
- 설치된 `exam-tidy`에 `build`가 없는 경우에도 이 체크아웃에서 `cargo run --locked --quiet -p exam-tidy -- build …`로 바로 진행할 수 있다.
