# fru1t-tui-utils

후르츠의 CLI와 TUI 도구들.

터미널에서 매일 쓰는 작은 도구를 한 저장소에 모아 두었습니다.
Rust 앱은 루트 Cargo workspace로 묶여 있고, `tp-cli`는 pnpm으로 관리합니다.

## 도구

| 디렉터리 | 종류 | 설명 |
| --- | --- | --- |
| [`todo-tui`](./todo-tui) | TUI (Rust) | 프로젝트 탭과 3뎁스 하위 목표를 지원하는 vim 스타일 할 일 앱 |
| [`til-tui`](./til-tui) | TUI (Rust) | 오늘 배운 내용을 주 단위로 쌓는 터미널 메모장 |
| [`diff-tui`](./diff-tui) | TUI (Rust) | 테스트를 숨기고 현재 변경이나 두 브랜치의 Git diff를 탐색하는 리뷰 도구 |
| [`pr-tui`](./pr-tui) | TUI (Rust) | 내가 연 GitHub PR을 전체, 조직, 레포 범위로 골라 스택, 코멘트, 미해결 스레드, PR 사이의 참조와 함께 보는 화면 |
| [`tp-cli`](./tp-cli) | CLI (TypeScript) | 디렉터리를 북마크하고 한 번에 이동하는 `tp` 명령 |
| [`tui-kit`](./tui-kit) | 라이브러리 (Rust) | Rust TUI 앱이 함께 쓰는 터미널 세션, 입력창, 키 안내, SQLite, 클립보드, undo |

Rust 앱은 ratatui + SQLite 구성을 `tui-kit`으로 공유하고, 의존성 버전은 루트 `Cargo.toml`의 `[workspace.dependencies]`에서 관리합니다.
`tp-cli`는 npm에 `@fru1tworld/tp`로 배포되며, bash·zsh·fish·nushell 셸 함수를 제공합니다.

## 빌드와 검사

mise가 설치된 환경에서 포맷·린트·테스트·빌드를 한 번에 실행합니다.

    mise run check          # 전체
    mise run check:rust     # Rust workspace만
    mise run check:tp       # tp-cli만

mise 없이 실행하려면 Rust는 `cargo build --release`, tp-cli는 `pnpm install && pnpm build`를 사용합니다.
GitHub Actions에서도 같은 검사를 실행합니다.

자세한 사용법과 키 조작은 각 디렉터리의 README를 참고하세요.
