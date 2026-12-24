//! An application orders against these sets by name.

use bevy::{
    app::{App, First, Last, PreUpdate},
    ecs::schedule::{ScheduleLabel, SystemSet},
};

use crate::{ClickTimingSystems, HeadlessPlugins, ScenarioPlayerPlugin, ScenarioSystems};

fn members(app: &mut App, schedule: impl ScheduleLabel, set: impl SystemSet) -> Vec<String> {
    app.world_mut()
        .try_schedule_scope(schedule, |world, schedule| {
            assert!(schedule.initialize(world).is_ok(), "the schedule builds");
            let Ok(keys) = schedule.graph().systems_in_set(set.intern()) else {
                return Vec::new();
            };
            let Ok(systems) = schedule.systems() else {
                return Vec::new();
            };
            let mut names: Vec<String> = systems
                .filter(|(key, _)| keys.contains(key))
                .map(|(_, system)| system.name().shortname().to_string())
                .collect();
            names.sort();
            names
        })
        .unwrap_or_default()
}

#[test]
fn the_headless_app_and_the_player_put_their_systems_in_named_sets() {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), ScenarioPlayerPlugin));
    assert_eq!(
        members(&mut app, PreUpdate, ClickTimingSystems),
        ["time_clicks_in_script_frames"]
    );
    assert_eq!(
        members(&mut app, Last, ScenarioSystems::FailCaughtErrors),
        ["fail_caught_errors"]
    );
    assert_eq!(
        members(&mut app, First, ScenarioSystems::SyncErrorHandler),
        ["sync_error_handler"]
    );
}

#[cfg(feature = "record")]
#[test]
fn the_recorder_puts_its_systems_in_named_sets() {
    use bevy::app::Startup;

    use crate::{RecorderSystems, recorder::RecorderSupport};

    let mut app = App::new();
    app.add_plugins(RecorderSupport);
    assert_eq!(
        members(&mut app, First, RecorderSystems::StopClock),
        ["stop_clock_for_picture"]
    );
    assert_eq!(
        members(&mut app, Startup, RecorderSystems::CreateTarget),
        ["create_target"]
    );
    assert_eq!(
        members(&mut app, PreUpdate, RecorderSystems::FollowWindow),
        ["follow_window"]
    );
    assert_eq!(
        members(&mut app, Last, RecorderSystems::CheckPicture),
        ["request_check_picture"]
    );
}

#[cfg(feature = "gallery")]
#[test]
fn the_gallery_puts_its_systems_in_named_sets() {
    use bevy::app::{PostUpdate, Startup, Update};

    use crate::{Gallery, GalleryPlugin, GallerySystems};

    let mut app = App::new();
    app.add_plugins((
        HeadlessPlugins::default(),
        GalleryPlugin::new(Gallery::new()),
    ));
    assert_eq!(
        members(&mut app, Startup, GallerySystems::Setup),
        ["spawn_scenarios_pointer", "spawn_window"]
    );
    assert_eq!(
        members(&mut app, PreUpdate, GallerySystems::AssertCursor),
        ["assert_script_cursor"]
    );
    assert_eq!(
        members(&mut app, PreUpdate, ClickTimingSystems),
        ["time_clicks", "time_clicks_in_script_frames"]
    );
    assert_eq!(
        members(&mut app, PostUpdate, GallerySystems::RestoreCursor),
        ["restore_real_cursor"]
    );
    assert_eq!(
        members(&mut app, Update, GallerySystems::Reload),
        ["reload_changed_files"]
    );
    assert_eq!(
        members(&mut app, Update, GallerySystems::Ui),
        [
            "filter_entries",
            "follow_steps",
            "name_failed_variants",
            "place_scenarios_window",
            "rebuild_catalog",
            "reveal_selected",
            "scroll_catalog",
            "split_panels",
            "style_controls",
            "update_details",
            "update_labels",
        ]
    );
    assert_eq!(
        members(&mut app, First, GallerySystems::Clock),
        ["apply_requests", "follow_script", "route_keys"]
    );
    assert_eq!(
        members(&mut app, Update, GallerySystems::Exit),
        ["exit_with_either_window"]
    );
    assert_eq!(
        members(&mut app, Last, GallerySystems::Exit),
        ["exit_with_either_window", "ignore_app_exit"]
    );
}
