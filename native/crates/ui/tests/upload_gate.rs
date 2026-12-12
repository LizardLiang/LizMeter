use lizmeter_ui::md_editor::accepts_uploads;

#[test]
fn a_file_with_no_todo_is_taken_only_when_the_host_opted_in() {
  assert!(!accepts_uploads(None, false), "default: create-first hint");
  assert!(accepts_uploads(None, true), "opted in: Attach is emitted");
  assert!(accepts_uploads(Some(7), false), "an existing todo always takes it");
  assert!(accepts_uploads(Some(7), true));
}
