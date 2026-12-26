use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Stylize},
    widgets::{Clear, ListItem, Paragraph},
};

use super::{panel, selectable_list};
use crate::{
    app::{App, BranchPicker, Dialog},
    appearance::Palette,
    git::escape_controls,
};

const POPUP_MAX_WIDTH: u16 = 82;
const POPUP_MAX_HEIGHT: u16 = 26;
const HELP: &str = concat!(
    "v / Tab       보기 전환 / 코드 펼치기\n",
    "Enter         파일 열기 / 폴더 접기·펼치기\n",
    "Left / Right  폴더 이동 / 코드 가로 스크롤\n",
    "j / k, 화살표  현재 창에서 이동\n",
    "n / p         다음 / 이전 파일\n",
    "x             선택한 파일 리뷰 완료 표시 / 해제\n",
    "N / P         다음 / 이전 리뷰하지 않은 파일\n",
    "y             선택한 경로 복사\n",
    "PgUp / PgDn   한 페이지 위 / 아래\n",
    "Ctrl-u / d    반 페이지 위 / 아래\n",
    "g / G         처음 / 끝\n",
    "[ / ]         이전 / 다음 hunk\n",
    "i / I         들여쓰기 압축 / 들여쓰기 가이드\n",
    "W             공백 무시 켜기 / 끄기\n",
    "+ / -         문맥 줄 수 늘리기 / 줄이기 (3, 10, 25, 전체)\n",
    "t             테스트 표시 / 숨기기\n",
    "T             다크 / 라이트 테마\n",
    "/             파일 경로 필터\n",
    "b             FROM, TO 브랜치 차례로 선택\n",
    "m             브랜치 비교 기준 merge-base / tip 전환\n",
    "w / s / u     작업 트리 / 스테이징 / 언스테이징\n",
    "r             비교 다시 읽기\n",
    "q / Ctrl-c    종료\n",
    "Esc / ?       도움말 닫기",
);

pub(super) fn draw_dialog(frame: &mut Frame, app: &mut App, body: Rect) {
    let selection = Palette::of(app.display.appearance).selection;
    let Some(dialog) = &mut app.dialog else {
        return;
    };
    let area = popup(body);
    frame.render_widget(Clear, area);
    match dialog {
        Dialog::Help => {
            frame.render_widget(Paragraph::new(HELP).block(panel(" 키 ", true)), area);
        }
        Dialog::Branches(picker) => draw_branch_picker(frame, picker, area, selection),
    }
}

fn draw_branch_picker(frame: &mut Frame, picker: &mut BranchPicker, area: Rect, selection: Color) {
    let title = match &picker.from {
        Some(from) => format!(
            " TO 브랜치 (FROM: {}) [{}] ",
            escape_controls(from),
            picker.base.label()
        ),
        None => format!(" FROM 브랜치 [{}] ", picker.base.label()),
    };
    let block = panel(&title, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [input, choices, hint] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(
        Paragraph::new(format!("검색: {}", escape_controls(&picker.query))).yellow(),
        input,
    );
    let mut items: Vec<_> = picker
        .matching()
        .map(|name| ListItem::new(escape_controls(name)))
        .collect();
    if items.is_empty() {
        items.push(ListItem::new("일치하는 브랜치가 없습니다"));
    }
    frame.render_stateful_widget(
        selectable_list(items, selection),
        choices,
        &mut picker.state,
    );
    frame.render_widget(
        Paragraph::new("입력 필터  ↑↓ 이동  Enter 선택  Esc 취소").dim(),
        hint,
    );
}

fn popup(area: Rect) -> Rect {
    let width = area.width.min(POPUP_MAX_WIDTH);
    let height = area.height.min(POPUP_MAX_HEIGHT);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}
