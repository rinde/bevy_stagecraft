use crate::common::*;
use crate::support::*;
use bevy::{
    app::AppExit,
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
    },
    prelude::*,
};
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryPlugin, GalleryRunReport, GalleryState, Scenario, Step,
};

fn type_text(app: &mut App, window: Entity, text: &str) {
    for character in text.chars() {
        let input = KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: Key::Character(character.to_string().into()),
            state: ButtonState::Pressed,
            text: Some(character.to_string().into()),
            repeat: false,
            window,
        };
        write_window_input(app, input);
        app.update();
    }
}

fn text_shown(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let found = texts.iter(world).find(|(_, text)| text.0 == name);
    let Some((label, _)) = found else {
        return false;
    };
    world
        .get::<Node>(label)
        .is_some_and(|node| node.display != Display::None)
}

fn entry_shown(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let label = texts
        .iter(world)
        .find(|(_, text)| text.0 == name)
        .expect("the catalogue lists the entry")
        .0;
    let head = world.get::<ChildOf>(label).expect("a head").parent();
    let item = world.get::<ChildOf>(head).expect("an entry").parent();
    world
        .get::<Node>(item)
        .is_some_and(|node| node.display != Display::None)
}

fn write_tagged(dir: &std::path::Path, name: &str, tags: &[&str]) {
    let ron = Scenario::new(name)
        .tags(tags.iter().copied())
        .steps([Step::wait(2)])
        .to_ron()
        .expect("a scenario exports");
    std::fs::write(dir.join(format!("{name}.ron")), ron).expect("written");
}

fn any_text_starts_with(app: &mut App, start: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<&Text>();
    texts.iter(world).any(|text| text.0.starts_with(start))
}

fn click_button(app: &mut App, label: &str) {
    let second = scenarios_window(app);
    settle(app);
    let at = button_center(app, label);
    move_in(app, second, at);
    app.update();
    app.update();
    click_in(app, second);
    app.update();
    app.update();
}

fn filtered(filter: &str) -> GalleryPlugin {
    GalleryPlugin::new(gallery())
        .with_reset(reset_app)
        .with_loop_pause(2)
        .with_filter(filter)
}

fn listed(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let found: Vec<Entity> = texts
        .iter(world)
        .filter(|(_, text)| text.0 == name)
        .map(|(entity, _)| entity)
        .collect();
    assert!(!found.is_empty(), "no row named {name}");
    found.into_iter().any(|mut at| {
        loop {
            if world
                .get::<Node>(at)
                .is_some_and(|node| node.display == Display::None)
            {
                break false;
            }
            match world.get::<ChildOf>(at) {
                Some(parent) => at = parent.parent(),
                None => break true,
            }
        }
    })
}

#[test]
fn the_tag_filter_limits_a_run_to_the_entries_carrying_the_tag() {
    let gallery = Gallery::new().group(
        "All",
        [adds(2).tags(["bridge"]), adds(3).tags(["slow"]), adds(4)],
    );
    assert_eq!(gallery.tags(), ["bridge", "slow"]);
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_tag("bridge")
            .with_run_all(),
    );
    for _ in 0..4_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    let report = app.world().resource::<GalleryRunReport>();
    let skipped: Vec<_> = report
        .outcomes
        .iter()
        .filter(|o| o.skipped())
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(skipped, ["add 3", "add 4"], "{}", report.summary());
}

#[test]
fn a_filter_and_a_tag_with_nothing_in_common_fail_the_run() {
    let gallery = Gallery::new().group("All", [adds(2).tags(["bridge"]), adds(3)]);
    let (exit, status) = run_to_exit(
        GalleryPlugin::new(gallery)
            .with_tag("bridge")
            .with_filter("add 3"),
    );
    assert_eq!(exit, AppExit::error());
    assert_eq!(
        status,
        "No scenario matches the filter \"add 3\" and the tag \"bridge\""
    );
}

#[test]
fn typing_in_the_filter_field_hides_the_entries_and_groups_that_do_not_match() {
    let mut app = gallery_app();
    let second = scenarios_window(&mut app);
    app.update();
    app.update();
    let field = button_center(&mut app, "Filter scenarios by name, description or group");
    move_in(&mut app, second, field);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_filter_focused());

    type_text(&mut app, second, "two");
    app.update();
    assert_eq!(app.world().resource::<GalleryState>().filter(), "two");
    assert!(entry_shown(&mut app, "add 2"), "its description matches");
    assert!(!entry_shown(&mut app, "add 3"));
    assert!(!entry_shown(&mut app, "restart button"));
    assert!(text_shown(&mut app, "Counting"));
    assert!(!text_shown(&mut app, "Names"));
    assert!(!text_shown(&mut app, "Forms"));

    real_key(&mut app, second, KeyCode::Backspace);
    real_key(&mut app, second, KeyCode::Backspace);
    real_key(&mut app, second, KeyCode::Backspace);
    app.update();
    assert_eq!(app.world().resource::<GalleryState>().filter(), "");
    assert!(entry_shown(&mut app, "restart button"));
    assert!(text_shown(&mut app, "Names"));
}

#[test]
fn keys_go_to_the_filter_field_while_it_has_focus_and_the_shortcuts_return_after() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    let second = scenarios_window(&mut app);
    ask(&mut app, GalleryAction::FocusFilter);
    type_text(&mut app, second, "a b");
    real_key(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        app.world().resource::<GalleryState>().is_playing(),
        "Space did not pause"
    );
    real_key(&mut app, second, KeyCode::Escape);
    app.update();
    let state = app.world().resource::<GalleryState>();
    assert!(!state.is_filter_focused());
    assert_eq!(state.filter(), "a b");
    real_key(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "Space pauses again"
    );
}

#[test]
fn a_click_elsewhere_in_the_scenarios_window_takes_the_focus_from_the_filter_field() {
    let mut app = gallery_app();
    let second = scenarios_window(&mut app);
    app.update();
    app.update();
    ask(&mut app, GalleryAction::FocusFilter);
    let pause = button_center(&mut app, "Play");
    move_in(&mut app, second, pause);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert!(!app.world().resource::<GalleryState>().is_filter_focused());
}

#[test]
fn choosing_a_tag_in_the_gallery_filters_the_catalogue_and_none_clears_it() {
    let mut app = variant_app([adds(2).tags(["bridge"]), adds(3)], default_and_large());
    ask(&mut app, GalleryAction::SelectTag(Some("bridge".into())));
    assert_eq!(app.world().resource::<GalleryState>().tag(), Some("bridge"));
    assert!(entry_shown(&mut app, "add 2"));
    assert!(!entry_shown(&mut app, "add 3"));
    ask(&mut app, GalleryAction::SelectTag(None));
    assert_eq!(app.world().resource::<GalleryState>().tag(), None);
    assert!(entry_shown(&mut app, "add 2"));
    assert!(entry_shown(&mut app, "add 3"));
}

#[test]
fn a_reload_that_adds_an_earlier_tag_keeps_the_filter_and_gives_the_tag_a_button() {
    let dir = scenario_dir("tag-added");
    write_tagged(&dir, "plain", &[]);
    write_tagged(&dir, "sluggish", &["slow"]);
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::SelectTag(Some("slow".into())));

    write_tagged(&dir, "zebra", &["alpha"]);
    let_the_gallery_look(&mut app);
    app.update();
    assert_eq!(app.world().resource::<GalleryState>().tag(), Some("slow"));
    assert!(entry_shown(&mut app, "sluggish"));
    assert!(!entry_shown(&mut app, "zebra"));
    assert!(!entry_shown(&mut app, "plain"));

    click_button(&mut app, "alpha");
    assert_eq!(app.world().resource::<GalleryState>().tag(), Some("alpha"));
    assert!(entry_shown(&mut app, "zebra"));
    assert!(!entry_shown(&mut app, "sluggish"));
}

#[test]
fn a_reload_that_removes_the_chosen_tag_says_so_and_shows_every_entry() {
    let notice = "No scenario is tagged #slow, showing all.";
    let dir = scenario_dir("tag-removed");
    write_tagged(&dir, "plain", &[]);
    write_tagged(&dir, "sluggish", &["slow"]);
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::SelectTag(Some("slow".into())));
    assert!(!any_text_starts_with(&mut app, notice));

    // The selected file restarts on reload, which must not lose the notice.
    write_tagged(&dir, "sluggish", &[]);
    let_the_gallery_look(&mut app);
    settle(&mut app);
    assert!(any_text_starts_with(&mut app, notice));
    assert!(entry_shown(&mut app, "plain"));
    assert!(entry_shown(&mut app, "sluggish"));

    write_tagged(&dir, "sluggish", &["slow"]);
    let_the_gallery_look(&mut app);
    settle(&mut app);
    assert!(!any_text_starts_with(&mut app, notice));
    assert!(!entry_shown(&mut app, "plain"), "the tag applies again");

    write_tagged(&dir, "sluggish", &[]);
    let_the_gallery_look(&mut app);
    click_button(&mut app, "all");
    assert_eq!(app.world().resource::<GalleryState>().tag(), None);
    assert!(!any_text_starts_with(&mut app, notice));
}

#[test]
fn a_starting_filter_narrows_the_list_and_shows_in_the_field() {
    let mut app = app_with(filtered("counting"));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.filter(), "counting");
    assert_eq!(state.selected(), None, "several match, none is picked");
    assert!(shows(&mut app, "counting"), "the field shows the text");
    assert!(listed(&mut app, "add 2"));
    assert!(listed(&mut app, "add 3"));
    assert!(!listed(&mut app, "restart button"));
}

#[test]
fn a_starting_filter_with_one_match_plays_it_at_once() {
    let mut app = app_with(filtered("add 3"));
    assert_eq!(app.world().resource::<GalleryState>().selected(), Some(1));
    run_until(&mut app, 500, finished);
    assert_eq!(count(app.world()), 3);
}

#[test]
fn run_all_with_a_filter_plays_only_the_matches() {
    let mut app = app_with(filtered("counting").with_run_all());
    for _ in 0..2_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    assert_eq!(exit_asked(&app), Some(AppExit::Success));
    let report = app.world().resource::<GalleryRunReport>();
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["add 2", "add 3"]);
}

#[test]
fn run_all_with_a_filter_matching_nothing_exits_with_an_error() {
    let mut app = app_with(filtered("zzz").with_run_all());
    for _ in 0..200 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    assert_eq!(exit_asked(&app), Some(AppExit::error()));
    assert_eq!(app.world().resource::<GalleryRunReport>().outcomes, []);
}
