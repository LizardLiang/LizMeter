//! The real Todos page in gpui's headless window: the mouse, the wheel and the keys go in, the target comes out.
//! The headless window never runs next-frame callbacks, so a test calls `settle_moved` where the app
//! would have run it.

use super::*;
use core::prelude::v1::test;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lizmeter_db::data_location::DataLocation;
use lizmeter_services::os::RecordingHost;

struct Shell(Entity<TodosPage>);

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_row().child(self.0.clone())
    }
}

/// Thirty todos in each of the first two states, in a window that shows about seventeen rows.
fn setup(cx: &mut TestAppContext) -> (tempfile::TempDir, Entity<TodosPage>, &mut VisualTestContext) {
    cx.update(lizmeter_ui::text_input::bind_keys);
    scrollbar::reset_all();
    let tmp = tempfile::tempdir().unwrap();
    let (user, projects) = (tmp.path().join("u"), tmp.path().join("p"));
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&projects).unwrap();
    let (svc, _) = Services::open(DataLocation::new(&user), Arc::new(RecordingHost::default()), &projects).unwrap();
    let states = svc.list_todo_states().unwrap();
    for i in 0..60 {
        let state_id = Some(states[i / 30].id);
        svc.create_todo(&CreateTodoInput { title: format!("t{i}"), state_id, ..Default::default() }).unwrap();
    }
    let mut page = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let p = cx.new(|cx| TodosPage::new(svc, window, cx));
        p.update(cx, |p, cx| p.show(window, cx));
        page = Some(p.clone());
        Shell(p)
    });
    cx.simulate_resize(size(px(1000.0), px(700.0)));
    cx.run_until_parked();
    (tmp, page.unwrap(), cx)
}

fn edit(p: &Entity<TodosPage>, cx: &mut VisualTestContext, f: impl FnOnce(&mut TodosPage, &mut Window, &mut Context<TodosPage>)) {
    cx.update(|window, app| p.update(app, |p, cx| f(p, window, cx)));
    cx.run_until_parked();
}

fn see<T>(p: &Entity<TodosPage>, cx: &mut VisualTestContext, f: impl FnOnce(&TodosPage, &App) -> T) -> T {
    p.read_with(cx, |p, app| f(p, app))
}

fn target(p: &Entity<TodosPage>, cx: &mut VisualTestContext) -> Option<i64> {
    see(p, cx, |p, _| p.focused)
}

fn menu_todo(p: &Entity<TodosPage>, cx: &mut VisualTestContext) -> Option<i64> {
    see(p, cx, |p, app| match &p.overlay {
        Overlay::Quick(m) => Some(m.read(app).todo_id),
        _ => None,
    })
}

fn under(p: &Entity<TodosPage>, cx: &mut VisualTestContext, at: Point<Pixels>) -> Option<i64> {
    see(p, cx, |p, _| p.row_under(at))
}

/// Wholly inside the viewport and, with a selection, above the bulk bar.
fn in_sight(p: &Entity<TodosPage>, cx: &mut VisualTestContext, id: i64) -> bool {
    see(p, cx, |p, _| {
        let (top, bottom, _) = p.row_anchor(id);
        let g = p.geo.get().unwrap();
        let floor = p.bulk_at.get().filter(|_| !p.selected.is_empty()).map_or(g.vp_top + g.vp_h, |b| f32::from(b.origin.y));
        p.layout.index_of_row(&p.groups, id).is_some() && top >= g.vp_top - 0.5 && bottom <= floor + 0.5
    })
}

fn on_row() -> Point<Pixels> {
    point(px(500.0), px(400.0))
}

/// Left of the list: on the page, on no row.
fn margin() -> Point<Pixels> {
    point(px(5.0), px(400.0))
}

fn hover(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
}

fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>, dy: f32) {
    cx.simulate_event(ScrollWheelEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.0), px(dy))), ..Default::default() });
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// What the nav rail does when the user leaves the page and comes back: every scroller to the top.
fn page_switch(p: &Entity<TodosPage>, cx: &mut VisualTestContext) {
    scrollbar::reset_all();
    edit(p, cx, |p, window, cx| p.show(window, cx));
}

fn state_of(p: &Entity<TodosPage>, cx: &mut VisualTestContext, id: i64) -> i64 {
    see(p, cx, |p, _| p.todo(id).unwrap().state.id)
}

#[gpui::test]
fn shortcut_on_a_hovered_row(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    keys(cx, "down");
    let before = target(&p, cx);
    hover(cx, on_row());
    let hovered = under(&p, cx, on_row());
    assert!(hovered.is_some() && hovered != before);
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), hovered);
}

#[gpui::test]
fn wheel_brings_a_new_row_under_the_mouse(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let first = target(&p, cx);
    wheel(cx, on_row(), -360.0);
    let arrived = under(&p, cx, on_row());
    assert!(arrived.is_some() && arrived != first);
    assert_eq!(target(&p, cx), arrived);
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), arrived);
}

#[gpui::test]
fn moved_todo_is_off_screen(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let moved = target(&p, cx).unwrap();
    let (label, other) = see(&p, cx, |p, _| (p.states[1].label.clone(), p.states[1].id));
    keys(cx, "s");
    cx.simulate_input(&label);
    keys(cx, "enter");
    assert_eq!(state_of(&p, cx, moved), other);
    assert!(!in_sight(&p, cx, moved));
    edit(&p, cx, |p, window, cx| p.settle_moved(moved, window, cx));
    assert_eq!(target(&p, cx), under(&p, cx, on_row()), "no mouse move and no key");
    assert_ne!(target(&p, cx), Some(moved));
}

#[gpui::test]
fn a_late_settle_leaves_an_open_menu_alone(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let id = target(&p, cx).unwrap();
    hover(cx, margin());
    keys(cx, "s");
    edit(&p, cx, |p, window, cx| {
        p.scroll().set_offset(point(px(0.0), px(-900.0)));
        window.refresh();
        cx.notify();
    });
    cx.simulate_mouse_move(on_row(), None, Modifiers::default());
    edit(&p, cx, |p, window, cx| p.settle_moved(id, window, cx));
    assert_eq!(target(&p, cx), Some(id));
}

#[gpui::test]
fn target_off_screen_with_a_row_under_the_mouse(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    wheel(cx, on_row(), -900.0);
    let gone = target(&p, cx).unwrap();
    page_switch(&p, cx);
    let resting = under(&p, cx, on_row());
    assert!(!in_sight(&p, cx, gone) && resting.is_some());
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), resting);
    assert_eq!(target(&p, cx), resting);
}

#[gpui::test]
fn target_off_screen_with_no_row_under_the_mouse(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let id = target(&p, cx).unwrap();
    hover(cx, margin());
    for key in ["s", "p", "d", "shift-p", "t", "l", "shift-l", "shift-c", "ctrl-c", "ctrl-shift-o", "enter"] {
        wheel(cx, margin(), -900.0);
        assert!(!in_sight(&p, cx, id), "{key}: the wheel over the margin left the target on screen");
        keys(cx, key);
        assert_eq!(target(&p, cx), Some(id), "{key}");
        let acted = see(&p, cx, |p, app| match (&p.overlay, &p.dialog, &p.detail, p.copy) {
            (Overlay::Quick(m), ..) => m.read(app).todo_id == id,
            (_, Dialog::Picker(_) | Dialog::Create(_), ..) | (_, _, Some(_), _) | (.., Some(_)) => true,
            _ => false,
        });
        assert!(acted, "{key} did nothing");
        if key != "enter" {
            assert!(in_sight(&p, cx, id), "{key} acted on a row out of sight");
        }
        edit(&p, cx, |p, window, cx| {
            p.dialog = Dialog::None;
            p.detail = None;
            p.close_overlay(window, cx);
        });
    }
}

#[gpui::test]
fn target_under_the_bulk_bar_is_scrolled_clear_of_it(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    edit(&p, cx, |p, _, cx| {
        let first = p.visible()[0];
        p.toggle_select(first, false, cx);
    });
    hover(cx, margin());
    for _ in 0..25 {
        keys(cx, "down");
    }
    let id = target(&p, cx).unwrap();
    assert!(in_sight(&p, cx, id), "the arrow keys left the target under the bar");
    wheel(cx, margin(), -900.0);
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), Some(id));
    assert!(in_sight(&p, cx, id));
}

#[gpui::test]
fn back_after_stepping_to_another_todo(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let opened = target(&p, cx).unwrap();
    keys(cx, "enter");
    let stepped = see(&p, cx, |p, _| p.visible()[45]);
    let detail = see(&p, cx, |p, _| p.detail.clone()).unwrap();
    detail.update(cx, |_, cx| cx.emit(DetailEvent::Navigate(stepped)));
    cx.run_until_parked();
    let detail = see(&p, cx, |p, _| p.detail.clone()).unwrap();
    detail.update(cx, |_, cx| cx.emit(DetailEvent::Back(stepped)));
    cx.run_until_parked();
    assert_ne!(opened, stepped);
    assert_eq!(target(&p, cx), Some(stepped));
    assert_eq!(see(&p, cx, |p, _| p.flash.map(|(id, _)| id)), Some(stepped), "the flashing row is the target");
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), Some(stepped));
}

#[gpui::test]
fn down_arrow_in_the_state_menu(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let id = target(&p, cx).unwrap();
    let ordered = see(&p, cx, |p, _| p.groups.iter().map(|g| g.state.id).collect::<Vec<_>>());
    keys(cx, "s down enter");
    assert_eq!(state_of(&p, cx, id), ordered[1]);
    assert_eq!(menu_todo(&p, cx), None);
}

#[gpui::test]
fn arrows_move_the_priority_menu_both_ways(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let id = target(&p, cx).unwrap();
    let priority = |p: &TodosPage| p.todo(id).unwrap().priority;
    let before = see(&p, cx, |p, _| priority(p));
    keys(cx, "p down down up enter");
    let after = see(&p, cx, |p, _| priority(p));
    assert_ne!(before, after);
}

#[gpui::test]
fn arrows_scroll_a_long_shortcut_menu_to_the_active_option(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    edit(&p, cx, |p, _, cx| {
        for i in 0..20 {
            p.svc.create_todo_label(&CreateTodoLabelInput { name: format!("label {i:02}"), color: None }).unwrap();
        }
        p.reload(cx);
    });
    hover(cx, on_row());
    keys(cx, "t");
    let menu = see(&p, cx, |p, _| match &p.overlay {
        Overlay::Quick(m) => m.clone(),
        _ => panic!("no menu"),
    });
    assert_eq!(menu.read_with(cx, |m, _| m.scrolled()), 0.0);
    for _ in 0..15 {
        keys(cx, "down");
    }
    assert!(menu.read_with(cx, |m, _| m.scrolled()) > 0.0);
    cx.simulate_input("l");
    cx.run_until_parked();
    assert_eq!(menu.read_with(cx, |m, _| m.scrolled()), 0.0, "typing makes the first option active, so it shows");
}

/// From here on a todo cannot be updated or deleted, and a project or label cannot be created.
fn block_writes(p: &Entity<TodosPage>, cx: &mut VisualTestContext) {
    let svc = see(p, cx, |p, _| p.svc.clone());
    svc.with_db(|db| {
        for (table, op) in [("todos", "UPDATE"), ("todos", "DELETE"), ("todo_projects", "INSERT"), ("todo_labels", "INSERT")] {
            db.conn().execute_batch(&format!("CREATE TRIGGER block_{table}_{op} BEFORE {op} ON {table} BEGIN SELECT RAISE(ABORT, 'blocked write'); END")).unwrap();
        }
        Ok(())
    })
    .unwrap();
}

#[gpui::test]
fn a_change_fails_to_save(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    block_writes(&p, cx);
    hover(cx, on_row());
    let id = target(&p, cx).unwrap();
    let failed = |p: &Entity<TodosPage>, cx: &mut VisualTestContext, what: &str| {
        let error = see(p, cx, |p, _| p.error.clone());
        assert!(error.as_deref().is_some_and(|e| e.contains("blocked write")), "{what}: {error:?}");
        edit(p, cx, |p, window, cx| {
            p.close_overlay(window, cx);
            p.reload(cx);
        });
        assert_eq!(see(p, cx, |p, _| p.error.clone()), None, "{what}: an old error stays");
    };

    keys(cx, "s down enter");
    failed(&p, cx, "shortcut menu");
    keys(cx, "shift-p");
    cx.simulate_input("new project");
    keys(cx, "enter");
    failed(&p, cx, "new project");
    keys(cx, "t");
    cx.simulate_input("new label");
    keys(cx, "enter");
    failed(&p, cx, "new label");
    edit(&p, cx, |p, window, cx| p.on_action(id, ActionChoice::Delete, window, cx));
    failed(&p, cx, "menu delete");
    edit(&p, cx, |p, _, cx| {
        p.toggle_select(id, false, cx);
        p.delete_selected(cx);
    });
    failed(&p, cx, "bulk delete");
    edit(&p, cx, |p, _, cx| {
        p.begin_drag(id, cx);
        p.drop_rows(Some(1), cx);
    });
    failed(&p, cx, "drag and drop");
    let bulk = see(&p, cx, |p, _| p.bulk_select.clone());
    let other = see(&p, cx, |p, _| p.states[1].id);
    edit(&p, cx, |p, _, cx| p.toggle_select(id, false, cx));
    bulk.update(cx, |_, cx| cx.emit(SelectEvent::Change(other.to_string())));
    cx.run_until_parked();
    failed(&p, cx, "bulk move");
}

#[gpui::test]
fn outside_change_removes_the_menus_todo(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    for open in ["quick menu", "action menu"] {
        hover(cx, margin());
        hover(cx, on_row());
        let id = target(&p, cx).unwrap();
        if open == "quick menu" {
            keys(cx, "s");
        } else {
            cx.simulate_mouse_down(on_row(), MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(on_row(), MouseButton::Right, Modifiers::default());
            cx.run_until_parked();
        }
        assert!(!see(&p, cx, |p, _| matches!(p.overlay, Overlay::None)), "{open} did not open");
        see(&p, cx, |p, _| p.svc.delete_todo(id).unwrap());
        edit(&p, cx, |p, _, cx| p.reload_after_outside_write(cx));
        assert!(see(&p, cx, |p, _| matches!(p.overlay, Overlay::None)), "{open} stayed");
        keys(cx, "down s");
        assert!(menu_todo(&p, cx).is_some(), "{open}: the keys reach nothing");
        keys(cx, "escape");
    }
}

fn save_fails(p: &Entity<TodosPage>, cx: &mut VisualTestContext, message: &str) {
    edit(p, cx, |p, _, cx| {
        p.fail(message);
        p.reload(cx);
    });
}

#[gpui::test]
fn a_save_error_is_seen_wherever_the_list_is_scrolled(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    let long = "blocked write: the database file is locked by another process. ".repeat(6);
    save_fails(&p, cx, &long);
    let g = see(&p, cx, |p, _| p.geo.get().unwrap());
    let at_top = cx.debug_bounds("todo-error").unwrap();
    assert!(f32::from(at_top.top()) >= g.vp_top + 32.0, "covers the toolbar: {at_top:?}");
    assert!(f32::from(at_top.bottom()) <= g.vp_top + g.panel_y, "covers the first rows: {at_top:?}");
    assert!(f32::from(at_top.size.height) > 40.0, "a long message wraps: {at_top:?}");
    wheel(cx, margin(), -900.0);
    let scrolled = cx.debug_bounds("todo-error").unwrap();
    assert!(f32::from(scrolled.top()) >= g.vp_top && f32::from(scrolled.bottom()) <= g.vp_top + g.vp_h, "{scrolled:?}");

    // Over the error there is no row, and the target stays.
    hover(cx, on_row());
    let held = target(&p, cx);
    hover(cx, scrolled.center());
    assert_eq!(under(&p, cx, scrolled.center()), None);
    assert_eq!(target(&p, cx), held);

    // A row hidden behind the error is out of sight: a shortcut brings it clear first.
    let id = held.unwrap();
    hover(cx, margin());
    let top = see(&p, cx, |p, _| p.row_anchor(id).0);
    wheel(cx, margin(), f32::from(scrolled.top()) - top);
    assert!(see(&p, cx, |p, _| p.row_anchor(id).1) <= f32::from(scrolled.bottom()), "the row is behind the error");
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), Some(id));
    assert!(see(&p, cx, |p, _| p.row_anchor(id).0) >= f32::from(scrolled.bottom()) - 0.5, "acted on a row behind the error");
    keys(cx, "escape");

    // The arrow keys stop short of it too.
    for _ in 0..30 {
        keys(cx, "up");
        let id = target(&p, cx).unwrap();
        let error = cx.debug_bounds("todo-error").unwrap();
        assert!(see(&p, cx, |p, _| p.row_anchor(id).0) >= f32::from(error.bottom()) - 0.5, "{id} is behind the error");
    }

    edit(&p, cx, |p, _, cx| p.reload(cx));
    assert_eq!(see(&p, cx, |p, _| p.error.clone()), None);
}

#[gpui::test]
fn a_pointer_outside_the_window_is_over_no_row(cx: &mut TestAppContext) {
    let (_tmp, p, cx) = setup(cx);
    hover(cx, on_row());
    let id = target(&p, cx).unwrap();
    wheel(cx, margin(), -900.0);
    assert!(!in_sight(&p, cx, id));
    // The last position seen is on a row, but the pointer has since left the window.
    hover(cx, on_row());
    edit(&p, cx, |p, _, cx| {
        p.focused = Some(id);
        p.pointer_left = true;
        cx.notify();
    });
    keys(cx, "s");
    assert_eq!(menu_todo(&p, cx), Some(id), "a row took over from a pointer that is not there");
    assert!(in_sight(&p, cx, id));
    keys(cx, "escape");

    // The same once a write moves the target out of view.
    let (label, other) = see(&p, cx, |p, _| (p.states[1].label.clone(), p.states[1].id));
    keys(cx, "s");
    cx.simulate_input(&label);
    keys(cx, "enter");
    assert_eq!(state_of(&p, cx, id), other);
    assert!(!in_sight(&p, cx, id));
    edit(&p, cx, |p, window, cx| p.settle_moved(id, window, cx));
    assert_eq!(target(&p, cx), Some(id));

    // Back in the window, the row under it takes over again.
    edit(&p, cx, |p, _, _| p.pointer_left = false);
    edit(&p, cx, |p, window, cx| p.settle_moved(id, window, cx));
    assert_ne!(target(&p, cx), Some(id));
    assert_eq!(target(&p, cx), under(&p, cx, on_row()));
}

#[gpui::test]
fn the_shortcut_help_keeps_its_header_and_footer_inside_a_small_window(cx: &mut TestAppContext) {
    let (_tmp, _p, cx) = setup(cx);
    keys(cx, "?");
    for (w, h) in [(1200.0, 800.0), (760.0, 800.0), (600.0, 400.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        let dialog = cx.debug_bounds("shortcuts-dialog").unwrap();
        let header = cx.debug_bounds("shortcuts-header").unwrap();
        let footer = cx.debug_bounds("shortcuts-footer").unwrap();
        assert!(f32::from(dialog.bottom()) <= h, "{w}x{h}: {dialog:?}");
        assert!(header.top() >= dialog.top() && f32::from(header.size.height) >= 24.0, "{w}x{h}: {header:?}");
        assert!(footer.bottom() <= dialog.bottom(), "{w}x{h}: the footer {footer:?} spills out of {dialog:?}");
    }
}

#[gpui::test]
fn the_shortcut_list_scrolls_only_when_it_does_not_fit(cx: &mut TestAppContext) {
    let (_tmp, _p, cx) = setup(cx);
    let list = || scrollbar::keyed(SHORTCUTS_LIST, BarStyle::Global);
    cx.simulate_resize(size(px(1200.0), px(900.0)));
    keys(cx, "?");
    assert_eq!(f32::from(list().max_offset().height), 0.0, "everything fits, so nothing scrolls");

    cx.simulate_resize(size(px(600.0), px(400.0)));
    cx.run_until_parked();
    let at = cx.debug_bounds("shortcuts-list").unwrap().center();
    assert!(f32::from(list().max_offset().height) > 0.0);
    wheel(cx, at, -100.0);
    assert!(f32::from(list().offset().y) < 0.0, "the wheel scrolls the list");

    keys(cx, "escape ?");
    assert_eq!(f32::from(list().offset().y), 0.0, "the sheet opens at its top");

    // The toolbar's button opens it too.
    wheel(cx, at, -100.0);
    keys(cx, "escape");
    let help = cx.debug_bounds("todo-help").unwrap().center();
    cx.simulate_click(help, Modifiers::default());
    cx.run_until_parked();
    assert!(see(&_p, cx, |p, _| matches!(p.overlay, Overlay::Shortcuts)), "the button did not open the sheet");
    assert_eq!(f32::from(list().offset().y), 0.0, "the button opens the sheet at its top");
}
