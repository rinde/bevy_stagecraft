//! The typed constructors of a [`Check`], and `!check`.

use core::ops::Not;

use bevy::{
    ecs::{component::Component, resource::Resource},
    reflect::{GetTypeRegistration, Reflect, TypePath},
    state::state::States,
};

use super::{AppCheck, Check, Comparison, TextMatch, Tolerance, Unit, Value};
use crate::{extension::AppCheckValue, targets::Target};

#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct CountOf {
    with: Vec<String>,
}

impl CountOf {
    pub fn and<C: Component + TypePath>(mut self) -> Self {
        self.with.push(C::short_type_path().to_owned());
        self
    }

    #[must_use]
    pub fn is(self, comparison: Comparison) -> Check {
        Check::Count {
            with: self.with,
            is: comparison,
        }
    }

    #[must_use]
    pub fn eq(self, count: usize) -> Check {
        self.is(Comparison::Eq(Value::of(&count)))
    }

    #[must_use]
    pub fn ne(self, count: usize) -> Check {
        self.is(Comparison::Ne(Value::of(&count)))
    }

    #[must_use]
    pub fn lt(self, count: usize) -> Check {
        self.is(Comparison::Lt(Value::of(&count)))
    }

    #[must_use]
    pub fn le(self, count: usize) -> Check {
        self.is(Comparison::Le(Value::of(&count)))
    }

    #[must_use]
    pub fn gt(self, count: usize) -> Check {
        self.is(Comparison::Gt(Value::of(&count)))
    }

    #[must_use]
    pub fn ge(self, count: usize) -> Check {
        self.is(Comparison::Ge(Value::of(&count)))
    }

    #[must_use]
    pub fn between(self, low: usize, high: usize) -> Check {
        self.is(Comparison::Between(Value::of(&low), Value::of(&high)))
    }
}

#[derive(Debug, Clone, PartialEq)]
#[must_use]
pub struct FieldOf {
    target: Option<Target>,
    path: String,
    unit: Unit,
}

impl FieldOf {
    pub const fn logical(mut self) -> Self {
        self.unit = Unit::Logical;
        self
    }

    #[must_use]
    pub fn is(self, comparison: Comparison) -> Check {
        match self.target {
            Some(target) => Check::Component {
                target,
                path: self.path,
                unit: self.unit,
                is: comparison,
            },
            None => Check::Resource {
                path: self.path,
                unit: self.unit,
                is: comparison,
            },
        }
    }

    #[must_use]
    pub fn eq<T: Reflect + GetTypeRegistration + TypePath>(self, value: T) -> Check {
        self.is(Comparison::Eq(Value::of(&value)))
    }

    #[must_use]
    pub fn ne<T: Reflect + GetTypeRegistration + TypePath>(self, value: T) -> Check {
        self.is(Comparison::Ne(Value::of(&value)))
    }

    #[must_use]
    pub fn lt<T: Reflect + GetTypeRegistration + TypePath>(self, value: T) -> Check {
        self.is(Comparison::Lt(Value::of(&value)))
    }

    #[must_use]
    pub fn le<T: Reflect + GetTypeRegistration + TypePath>(self, value: T) -> Check {
        self.is(Comparison::Le(Value::of(&value)))
    }

    #[must_use]
    pub fn gt<T: Reflect + GetTypeRegistration + TypePath>(self, value: T) -> Check {
        self.is(Comparison::Gt(Value::of(&value)))
    }

    #[must_use]
    pub fn ge<T: Reflect + GetTypeRegistration + TypePath>(self, value: T) -> Check {
        self.is(Comparison::Ge(Value::of(&value)))
    }

    #[must_use]
    pub fn between<T: Reflect + GetTypeRegistration + TypePath>(self, low: T, high: T) -> Check {
        self.is(Comparison::Between(Value::of(&low), Value::of(&high)))
    }
}

/// A path that starts with its own separator (`.0`, `[2]`) is kept as it is.
pub(super) fn join_path(type_path: &str, field: &str) -> String {
    if field.is_empty() || field.starts_with(['.', '[', '#']) {
        format!("{type_path}{field}")
    } else {
        format!("{type_path}.{field}")
    }
}

impl Check {
    #[must_use]
    pub fn app<T: AppCheck + Reflect + GetTypeRegistration + TypePath>(check: T) -> Self {
        Self::App(AppCheckValue::of(check))
    }

    #[must_use]
    pub fn shows(text: impl Into<String>) -> Self {
        Self::Shows(text.into())
    }

    #[must_use]
    pub const fn hovered(target: Target) -> Self {
        Self::Hovered(target)
    }

    pub fn count<C: Component + TypePath>() -> CountOf {
        CountOf {
            with: vec![C::short_type_path().to_owned()],
        }
    }

    pub fn count_of(with: impl IntoIterator<Item = impl Into<String>>) -> CountOf {
        CountOf {
            with: with.into_iter().map(Into::into).collect(),
        }
    }

    pub fn resource<R: Resource + TypePath>(path: &str) -> FieldOf {
        FieldOf {
            target: None,
            path: join_path(R::short_type_path(), path),
            unit: Unit::Physical,
        }
    }

    pub fn component<C: Component + TypePath>(target: Target, path: &str) -> FieldOf {
        FieldOf {
            target: Some(target),
            path: join_path(C::short_type_path(), path),
            unit: Unit::Physical,
        }
    }

    #[must_use]
    pub fn in_state<S: States + Reflect + GetTypeRegistration + TypePath>(state: S) -> Self {
        Self::InState {
            state: S::short_type_path().to_owned(),
            value: Value::of(&state),
        }
    }

    #[must_use]
    pub const fn disabled(target: Target) -> Self {
        Self::Disabled(target)
    }

    #[must_use]
    pub const fn checked(target: Target) -> Self {
        Self::Checked(target)
    }

    #[must_use]
    pub const fn selected(target: Target) -> Self {
        Self::Selected(target)
    }

    #[must_use]
    pub const fn pressed(target: Target) -> Self {
        Self::Pressed(target)
    }

    #[must_use]
    pub const fn focused(target: Target) -> Self {
        Self::Focused(target)
    }

    #[must_use]
    pub const fn visible(target: Target) -> Self {
        Self::Visible(target)
    }

    #[must_use]
    pub const fn on_top(target: Target) -> Self {
        Self::OnTop(target)
    }

    #[must_use]
    pub const fn exists(target: Target) -> Self {
        Self::Exists(target)
    }

    #[must_use]
    pub const fn text_of(target: Target, matching: TextMatch) -> Self {
        Self::TextOf(target, matching)
    }

    #[must_use]
    pub fn tree(of: Target, tree: impl Into<String>) -> Self {
        Self::Tree {
            of,
            matches: tree.into(),
        }
    }

    #[must_use]
    pub fn all(checks: impl IntoIterator<Item = impl Into<Self>>) -> Self {
        Self::All(checks.into_iter().map(Into::into).collect())
    }

    #[must_use]
    pub fn screenshot(name: impl Into<String>) -> Self {
        Self::Screenshot {
            name: name.into(),
            of: None,
            tolerance: Tolerance::default(),
        }
    }

    #[must_use]
    pub fn screenshot_of(name: impl Into<String>, target: Target) -> Self {
        Self::Screenshot {
            name: name.into(),
            of: Some(target),
            tolerance: Tolerance::default(),
        }
    }

    #[must_use]
    pub const fn with_tolerance(mut self, tolerance: Tolerance) -> Self {
        if let Self::Screenshot { tolerance: own, .. } = &mut self {
            *own = tolerance;
        }
        self
    }

    #[must_use]
    pub fn any(checks: impl IntoIterator<Item = impl Into<Self>>) -> Self {
        Self::Any(checks.into_iter().map(Into::into).collect())
    }

    #[must_use]
    pub fn within(frames: u16, check: impl Into<Self>) -> Self {
        Self::Within(frames, Box::new(check.into()))
    }
}

impl Not for Check {
    type Output = Self;

    fn not(self) -> Self {
        Self::Not(Box::new(self))
    }
}
