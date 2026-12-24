//! The pick panel: the targets and checks of the picked node.

use bevy::ecs::hierarchy::ChildSpawnerCommands;

use super::{
    controls::{Control, panel_button},
    widgets::{DIM, TEXT, label, row},
};
use crate::{check::pick::Picked, gallery::pick::spelled, overlay::OverlayTheme};

/// ASCII: the bundled font has no other marks.
const TO_ADD: &str = "[+]";

const ADDED: &str = "[added]";

pub(super) fn spawn_pick_panel(
    panel: &mut ChildSpawnerCommands<'_>,
    picked: Option<&Picked>,
    destination: &str,
    theme: &OverlayTheme,
) {
    let Some(picked) = picked else {
        label(
            panel,
            "Pick mode: point at a node in the app window and click it",
            TEXT,
        );
        label(
            panel,
            "The app gets no input meanwhile; Escape ends it",
            DIM,
        );
        return;
    };
    label(panel, "Target (click another to use it)", DIM);
    row(panel, |row| {
        for (index, target) in picked.targets().iter().enumerate() {
            panel_button(
                row,
                Control::PickTarget(index),
                format!("{target:?}"),
                index == picked.chosen(),
            );
        }
    });
    if picked.checks().is_empty() {
        label(panel, "No built-in check holds for it", DIM);
    } else {
        label(
            panel,
            format!("Checks that hold now (click to add to {destination})"),
            DIM,
        );
    }
    for (index, check) in picked.checks().iter().enumerate() {
        let added = picked.is_added(check);
        let mark = if added { ADDED } else { TO_ADD };
        panel_button(
            panel,
            Control::PickCheck(index),
            format!("{mark} {}", spelled(check)),
            added,
        );
    }
    if picked.forms().is_empty() {
        return;
    }
    label(panel, "App checks (- and + change a value)", DIM);
    for (index, form) in picked.forms().iter().enumerate() {
        match &form.check {
            Ok(check) => {
                let added = picked.is_added(check);
                let mark = if added {
                    ADDED.to_owned()
                } else if form.holds {
                    theme.pass_mark.clone()
                } else {
                    theme.fail_mark.clone()
                };
                panel_button(
                    panel,
                    Control::FormCheck(index),
                    format!("{mark} {}", spelled(check)),
                    added,
                );
            }
            Err(why) => {
                label(panel, format!("{}: {why}", form.form.variant.form()), DIM);
            }
        }
        for (field, value) in form.form.values.iter().enumerate() {
            if !value.can_step() {
                continue;
            }
            let name = form
                .form
                .variant
                .fields
                .get(field)
                .and_then(|field| field.name.clone())
                .unwrap_or_else(|| field.to_string());
            row(panel, |row| {
                label(
                    row,
                    format!("  {name}: {}", value.ron().unwrap_or_default()),
                    DIM,
                );
                panel_button(row, Control::FormField(index, field, false), "-", false);
                panel_button(row, Control::FormField(index, field, true), "+", false);
            });
        }
    }
}
