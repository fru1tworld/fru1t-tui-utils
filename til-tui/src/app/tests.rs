use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

fn select_date(app: &mut App, date: NaiveDate) {
    app.selected_date = date;
    app.refresh(Some(RowKey::Date(date))).unwrap();
}

#[test]
fn toggling_appearance_persists_for_the_next_launch() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    assert_eq!(app.appearance, Appearance::Dark);

    app.apply(Action::ToggleAppearance).unwrap();

    assert_eq!(app.appearance, Appearance::Light);
    assert_eq!(
        app.repository.appearance().unwrap(),
        Some(Appearance::Light)
    );
}

#[test]
fn current_view_contains_monday_through_sunday_in_order() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    select_date(&mut app, NaiveDate::from_ymd_opt(2026, 9, 2).unwrap());

    assert_eq!(app.date_groups.len(), 7);
    assert_eq!(
        app.date_groups.first().unwrap().date,
        NaiveDate::from_ymd_opt(2026, 8, 31).unwrap()
    );
    assert_eq!(
        app.date_groups.last().unwrap().date,
        NaiveDate::from_ymd_opt(2026, 9, 6).unwrap()
    );
}

#[test]
fn browsing_weeks_preserves_the_selected_weekday() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    select_date(&mut app, NaiveDate::from_ymd_opt(2026, 9, 2).unwrap());

    app.apply(Action::BrowseWeek(-1)).unwrap();

    assert_eq!(
        app.selected_date,
        NaiveDate::from_ymd_opt(2026, 8, 26).unwrap()
    );
    assert_eq!(app.calendar_week().label(), "2026년 8월 4주차");
    assert_eq!(
        app.selected_row_key(),
        Some(RowKey::Date(app.selected_date))
    );
}

#[test]
fn collapsing_a_date_hides_only_its_entries() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    let date = NaiveDate::from_ymd_opt(2026, 8, 31).unwrap();
    app.repository.create_on(date, "기록 1").unwrap();
    app.repository.create_on(date, "기록 2").unwrap();
    select_date(&mut app, date);
    let expanded_count = app.visible_rows.len();

    app.apply(Action::ToggleCollapse).unwrap();

    assert!(app.is_collapsed(date));
    assert_eq!(app.visible_rows.len(), expanded_count - 2);
    assert_eq!(app.selected_row_key(), Some(RowKey::Date(date)));
}

#[test]
fn external_changes_sync_without_losing_the_collapsed_date_selection() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("til-tui-sync-{}-{unique}.db", std::process::id()));
    let repository = SqliteTilRepository::open(&path).unwrap();
    let external_repository = SqliteTilRepository::open(&path).unwrap();
    let mut app = App::new(repository).unwrap();
    let today = today();
    select_date(&mut app, today);
    app.apply(Action::ToggleCollapse).unwrap();

    let external_entry = external_repository
        .create_on(today, "외부에서 추가한 기록")
        .unwrap();
    app.sync_external_changes().unwrap();

    assert!(app.is_collapsed(today));
    assert_eq!(app.selected_row_key(), Some(RowKey::Date(today)));
    assert!(
        app.selected_date_entries()
            .iter()
            .any(|entry| entry.id == external_entry.id)
    );

    drop(app);
    drop(external_repository);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn undo_history_keeps_only_the_five_most_recent_changes() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    let date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    select_date(&mut app, date);
    for index in 0..6 {
        app.input = Input::new(format!("기록 {index}"));
        app.apply(Action::CommitInsert).unwrap();
    }

    for _ in 0..6 {
        app.apply(Action::Undo).unwrap();
    }

    let entries = app.repository.entries_on(date).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].content, "기록 0");
    assert_eq!(app.status, "되돌릴 작업이 없어요");
}

#[test]
fn undoing_a_tui_create_does_not_remove_an_external_create() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    let date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    select_date(&mut app, date);
    app.input = Input::new("TUI 기록".into());
    app.apply(Action::CommitInsert).unwrap();

    let external_entry = app.repository.create_on(date, "CLI 기록").unwrap();
    app.apply(Action::Undo).unwrap();

    let entries = app.repository.entries_on(date).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, external_entry.id);
    assert_eq!(entries[0].content, "CLI 기록");
}

#[test]
fn out_input_returns_the_selected_day_output_without_saving_out() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    let date = NaiveDate::from_ymd_opt(2026, 8, 31).unwrap();
    select_date(&mut app, date);
    app.input = Input::new("out".into());

    let Flow::Output(output) = app.apply(Action::CommitInsert).unwrap() else {
        panic!("out 입력은 출력과 함께 앱을 끝내야 한다");
    };

    assert_eq!(output, "- 2026-08-31\n  - (기록 없음)\n");
    assert!(
        !app.selected_date_entries()
            .iter()
            .any(|entry| entry.content == "out")
    );
}

#[test]
fn multiline_input_is_saved_as_one_entry() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    let date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    select_date(&mut app, date);
    app.input = Input::new("Lens\n- Get-Set\n- Set-Get".into());

    app.apply(Action::CommitInsert).unwrap();

    assert_eq!(app.selected_date_entries().len(), 1);
    assert_eq!(
        app.selected_date_entries()[0].content,
        "Lens\n- Get-Set\n- Set-Get"
    );
}

#[test]
fn week_output_joins_recorded_days_of_the_visible_week() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    let monday = NaiveDate::from_ymd_opt(2026, 8, 31).unwrap();
    let thursday = NaiveDate::from_ymd_opt(2026, 9, 3).unwrap();
    app.repository.create_on(monday, "월요일 기록").unwrap();
    app.repository.create_on(thursday, "목요일 기록").unwrap();
    app.repository
        .create_on(monday - Duration::days(1), "지난주 기록")
        .unwrap();
    select_date(&mut app, thursday);

    assert_eq!(
        app.formatted_week_output(),
        concat!(
            "- 2026-08-31\n",
            "  - 월요일 기록\n",
            "- 2026-09-03\n",
            "  - 목요일 기록\n",
        )
    );
}

#[test]
fn copying_an_empty_week_reports_that_there_is_nothing_to_copy() {
    let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
    select_date(&mut app, NaiveDate::from_ymd_opt(2026, 9, 2).unwrap());

    app.apply(Action::YankWeek).unwrap();

    assert_eq!(app.status, "복사할 기록이 없어요");
}
