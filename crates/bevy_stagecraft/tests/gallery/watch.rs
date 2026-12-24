use crate::{common::TestDir, support::*};
use bevy::prelude::*;
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryRunReport, GalleryState, Registry,
    Scenario, ScenarioResult, Step,
};

fn scenario_file(count: u32) -> String {
    Scenario::new("from a file")
        .steps([Step::wait(2)])
        .expect_check(Check::resource::<Count>(".0").eq(count))
        .to_ron()
        .expect("a scenario exports")
}

#[test]
fn saving_a_scenario_file_shows_its_new_result_without_restarting_the_gallery() {
    let dir = scenario_dir("edit");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(0) == Some(ScenarioResult::Passed)
    });
    std::fs::write(dir.join("a.ron"), scenario_file(15)).expect("written");
    let_the_gallery_look(&mut app);
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(0) == Some(ScenarioResult::Failed)
    });
    assert!(
        app.world()
            .resource::<Gallery>()
            .get(0)
            .is_some_and(|entry| entry.error().is_none())
    );
}

#[test]
fn a_file_with_a_syntax_error_shows_the_error_and_keeps_the_previous_version() {
    let dir = scenario_dir("broken");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::write(dir.join("a.ron"), "(this is not a scenario").expect("written");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    let entry = gallery.get(0).expect("the entry stays");
    assert!(entry.error().is_some(), "the error is kept for the catalog");
    assert!(!entry.is_unloaded(), "the previous version is still there");
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(0) == Some(ScenarioResult::Passed)
    });
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let_the_gallery_look(&mut app);
    assert!(
        app.world()
            .resource::<Gallery>()
            .get(0)
            .is_some_and(|entry| entry.error().is_none())
    );
}

#[test]
fn a_file_that_never_loaded_has_an_entry_that_cannot_be_played() {
    let dir = scenario_dir("never");
    std::fs::write(dir.join("a.ron"), "nonsense").expect("written");
    let mut app = watching_app(&dir);
    let entry = app.world().resource::<Gallery>().get(0).cloned();
    assert!(entry.is_some_and(|entry| entry.is_unloaded() && entry.error().is_some()));
    ask(&mut app, GalleryAction::Select(0));
    assert_eq!(app.world().resource::<GalleryState>().selected(), None);
}

#[test]
fn selecting_a_file_that_does_not_load_keeps_the_trace() {
    let dir = scenario_dir("refused-selection");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    std::fs::write(dir.join("b.ron"), "nonsense").expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 500, finished);
    assert!(app.world().resource::<GalleryState>().trace().is_some());
    ask(&mut app, GalleryAction::Select(1));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.selected(), Some(0));
    assert!(state.trace().is_some());
}

#[test]
fn a_new_scenario_file_is_added_to_the_catalog_and_the_selection_keeps_its_entry() {
    let dir = scenario_dir("added");
    std::fs::write(dir.join("b.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let_the_gallery_look(&mut app);
    assert_eq!(app.world().resource::<Gallery>().len(), 2);
    assert_eq!(app.world().resource::<GalleryState>().selected(), Some(0));
}

#[test]
fn the_catalog_entry_of_a_file_that_does_not_load_shows_why() {
    let dir = scenario_dir("shown");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::write(dir.join("a.ron"), "(this is not a scenario").expect("written");
    let_the_gallery_look(&mut app);
    app.update();
    app.update();
    let shown = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| {
            text.0
                .starts_with("Does not load, the previous version stays")
        });
    assert!(shown);
}

#[test]
fn a_directory_that_cannot_be_read_keeps_the_entries_and_recovers_on_a_later_scan() {
    let root = scenario_dir("unreadable");
    let dir = root.join("files");
    let away = root.join("away");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    std::fs::write(dir.join("b.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::rename(&dir, &away).expect("moved");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(gallery.len(), 2, "no entry is dropped");
    for at in 0..2 {
        let entry = gallery.get(at).expect("the entry stays");
        assert!(!entry.is_unloaded(), "the last version is kept");
        assert!(
            entry
                .error()
                .is_some_and(|error| error.starts_with("The directory could not be read")),
            "the failed scan is named: {:?}",
            entry.error()
        );
    }
    std::fs::rename(&away, &dir).expect("moved back");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(gallery.len(), 2);
    assert!((0..2).all(|at| gallery.get(at).is_some_and(|entry| entry.error().is_none())));
}

#[test]
fn files_in_subfolders_are_listed_and_one_that_does_not_load_is_named_by_its_path() {
    let dir = scenario_dir("subfolders");
    std::fs::create_dir_all(dir.join("shop")).expect("a folder");
    std::fs::write(dir.join("shop/buy.ron"), scenario_file(0)).expect("written");
    std::fs::write(dir.join("shop/sell.ron"), "nonsense").expect("written");
    let app = watching_app(&dir);
    let gallery = app.world().resource::<Gallery>();
    let listed: Vec<_> = gallery
        .entries()
        .map(|(_, entry)| (entry.source(), entry.scenario.name()))
        .collect();
    assert_eq!(
        listed,
        [
            (Some(dir.join("shop/buy.ron").as_path()), "from a file"),
            (Some(dir.join("shop/sell.ron").as_path()), "shop/sell"),
        ]
    );
}

#[test]
fn a_file_added_in_a_new_subfolder_appears_while_the_gallery_is_open() {
    let dir = scenario_dir("added-subfolder");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::create_dir_all(dir.join("shop")).expect("a folder");
    std::fs::write(dir.join("shop/buy.ron"), scenario_file(0)).expect("written");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(gallery.len(), 2);
    assert_eq!(
        gallery.get(1).and_then(|entry| entry.source()),
        Some(dir.join("shop/buy.ron").as_path())
    );
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(1) == Some(ScenarioResult::Passed)
    });
}

#[test]
fn files_the_gallery_wrote_itself_are_not_announced() {
    let dir = scenario_dir("own-files");
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", &dir, &Registry::default()))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::NewEmpty);
    ask(&mut app, GalleryAction::StopRecording);
    let saved = app.world().resource::<GalleryState>().status().to_owned();
    assert!(saved.starts_with("Saved "), "{saved}");
    let_the_gallery_look(&mut app);
    assert_eq!(app.world().resource::<Gallery>().len(), 1, "it is listed");
    assert_eq!(app.world().resource::<GalleryState>().status(), saved);

    // Unticking a check writes the file again.
    ask(&mut app, GalleryAction::ToggleSuggestion(0));
    let saved = app.world().resource::<GalleryState>().status().to_owned();
    assert!(saved.starts_with("Saved "), "{saved}");
    let_the_gallery_look(&mut app);
    assert_eq!(app.world().resource::<GalleryState>().status(), saved);

    std::fs::write(dir.join("other.ron"), scenario_file(0)).expect("written");
    let_the_gallery_look(&mut app);
    assert_eq!(
        app.world().resource::<GalleryState>().status(),
        "A new scenario file was added"
    );
}

fn same_name_in_two_folders(name: &str) -> TestDir {
    let dir = scenario_dir(name);
    for (folder, count) in [("bank", 0), ("shop", 1)] {
        std::fs::create_dir(dir.join(folder)).expect("a folder");
        std::fs::write(dir.join(folder).join("buy.ron"), scenario_file(count)).expect("written");
    }
    dir
}

#[test]
fn files_of_one_name_in_two_folders_are_told_apart_by_path_and_filtered_by_it() {
    let dir = same_name_in_two_folders("folders");
    let mut app = watching_app(&dir);
    settle(&mut app);
    assert!(shows(&mut app, "from a file (bank/buy.ron)"));
    assert!(shows(&mut app, "from a file (shop/buy.ron)"));
    assert_eq!(app.world().resource::<Gallery>().matching("shop/"), [1]);
}

#[test]
fn a_run_of_everything_names_files_of_one_name_by_their_path() {
    let dir = same_name_in_two_folders("folders-run");
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", &dir, &Registry::default()))
            .with_reset(reset_app)
            .with_run_all(),
    );
    update_until_exit(&mut app);
    let report = app.world().resource::<GalleryRunReport>();
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        ["from a file (bank/buy.ron)", "from a file (shop/buy.ron)"]
    );
}

#[test]
fn a_run_of_everything_adds_the_group_where_name_and_path_repeat() {
    let dirs = ["bank", "shop"].map(|name| {
        let dir = scenario_dir(&format!("groups-{name}"));
        std::fs::write(dir.join("buy.ron"), scenario_file(0)).expect("written");
        dir
    });
    let [bank, shop] = &dirs;
    std::fs::write(shop.join("sell.ron"), scenario_file(0)).expect("written");
    let gallery = Gallery::new()
        .directory("Bank", bank, &Registry::default())
        .directory("Shop", shop, &Registry::default())
        .group("Code", [Scenario::new("by hand").steps([Step::wait(1)])])
        .group("More", [Scenario::new("by hand").steps([Step::wait(1)])]);
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_run_all(),
    );
    update_until_exit(&mut app);
    let report = app.world().resource::<GalleryRunReport>();
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        [
            r#"from a file (buy.ron) in "Bank""#,
            r#"from a file (buy.ron) in "Shop""#,
            "from a file (sell.ron)",
            r#"by hand in "Code""#,
            r#"by hand in "More""#,
        ]
    );
}
