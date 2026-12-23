//! One type per extension point. A binary that declares its own leaves this out.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::panic,
    reason = "each test target uses some of this, and `Panics` does on purpose"
)]

use bevy::prelude::*;
use bevy_stagecraft::{
    AppCheck, AppSetup, AppTarget, AppView, CheckResult, Probe, ReflectAppCheck, ReflectAppSetup,
    ReflectAppTarget, ReflectAppView, Registry, ResolvedTarget, Target, resolve,
};

use crate::common::{Activations, spawn_ui};

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppCheck)]
pub enum UiCheck {
    ActivatedOnce,
    Activated(u32),
    Found(Target),
    ActivatedBetween { at_least: u32, at_most: u32 },
}

impl AppCheck for UiCheck {
    fn run(&self, probe: &Probe) -> CheckResult {
        let count = || {
            probe
                .resource::<Activations>()
                .map(|count| count.0)
                .ok_or_else(|| "nothing counts activations".to_owned())
        };
        match self {
            Self::ActivatedOnce => Self::Activated(1).run(probe),
            Self::Activated(wanted) => match count()? {
                found if found == *wanted => Ok(()),
                found => Err(format!("activated {found} times, not {wanted}")),
            },
            Self::Found(target) => resolve(probe.world(), target).map(|_| ()),
            Self::ActivatedBetween { at_least, at_most } => {
                let found = count()?;
                if (*at_least..=*at_most).contains(&found) {
                    Ok(())
                } else {
                    Err(format!("activated {found} times"))
                }
            }
        }
    }
}

#[derive(Reflect, Debug, Clone, PartialEq, Eq)]
#[reflect(AppSetup)]
pub enum UiSetup {
    PlainUi,
    Activated(u32),
    MissingSave(String),
    Panics,
}

impl AppSetup for UiSetup {
    fn build(&self, world: &mut World) -> Result<(), String> {
        match self {
            Self::PlainUi => spawn_ui(world),
            Self::Activated(count) => {
                spawn_ui(world);
                world.insert_resource(Activations(*count));
            }
            Self::MissingSave(file) => return Err(format!("there is no save `{file}`")),
            Self::Panics => panic!("the app setup blew up"),
        }
        Ok(())
    }
}

#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Arranged(pub UiView);

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppView)]
pub enum UiView {
    Plain,
    Zoomed(f32),
    Panics,
}

impl AppView for UiView {
    fn arrange(&self, world: &mut World) {
        assert!(*self != Self::Panics, "the app view blew up");
        world.insert_resource(Arranged(self.clone()));
    }
}

#[derive(Reflect, Debug, Clone, PartialEq, Eq)]
#[reflect(AppTarget)]
pub enum UiTarget {
    PauseButton,
    Showing(String),
}

impl AppTarget for UiTarget {
    fn resolve(&self, world: &World) -> Result<ResolvedTarget, String> {
        match self {
            Self::PauseButton => Ok(ResolvedTarget::at(Vec2::new(150.0, 50.0))),
            Self::Showing(text) => resolve(world, &Target::text(text.clone())),
        }
    }
}

pub fn registry() -> Registry {
    Registry::default()
}
