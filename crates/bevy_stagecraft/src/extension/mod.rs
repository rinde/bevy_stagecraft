//! The app's own setups, views, targets, checks and actions: one reflected enum each, marked with
//! `#[reflect(AppSetup)]`, `AppView`, `AppTarget`, `AppCheck` or `AppAction`.
//!
//! Bevy's type registry finds each enum: no registration call, no name. A second type for
//! one extension point is a load error naming both.
//!
//! A script writes a value inside `App(..)`. It is kept as RON text (an [`AppValue`]) until
//! the script loads against a [`Registry`](crate::Registry), so a misspelled variant is a
//! load error, not a failure part way through a run.

mod action;
pub(crate) mod check;
mod setup;
mod target;
mod view;

use alloc::{borrow::Cow, boxed::Box, format, string::String, sync::Arc};
use core::{
    any::{Any, TypeId},
    fmt,
    ops::Deref,
    panic::AssertUnwindSafe,
};

use std::path::Path;

use bevy::{
    ecs::{reflect::AppTypeRegistry, world::World},
    math::Vec2,
    reflect::{
        CreateTypeData, GetTypeRegistration, PartialReflect, Reflect, ReflectDeserialize,
        ReflectFromReflect, ReflectMut, ReflectRef, ReflectSerialize, TypeData, TypeInfo, TypePath,
        TypeRegistration, TypeRegistry,
        enums::VariantInfo,
        serde::{TypedReflectDeserializer, TypedReflectSerializer},
    },
};
use ron::value::RawValue;
use serde::{Deserialize, Serialize};

use self::check::{AppCheck, ReflectAppCheck};
pub use self::{
    action::{AppAction, ReflectAppAction},
    setup::{AppSetup, ReflectAppSetup, Setup},
    target::{AppTarget, ReflectAppTarget},
    view::{AppView, ReflectAppView, View},
};
pub use crate::problem::Extension;
use crate::{
    problem::{Problem, several_message},
    ron_text::{Examples, TARGET_FORM, explain_message, ron_options},
    targets::Target,
};

pub(crate) fn panic_detail(payload: Option<&Box<dyn Any + Send>>) -> String {
    payload
        .and_then(|payload| {
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
        })
        .map_or_else(String::new, |text| format!(": {text}"))
}

/// The player calls this code itself, so the world's error handler never sees its panics.
pub(crate) fn call_app<T>(what: fmt::Arguments<'_>, call: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(call))
        .map_err(|payload| format!("{what} panicked{}", panic_detail(Some(&payload))))
}

pub trait ExtensionPoint: TypePath + Send + Sync + 'static {
    type Data: TypeData + Clone;
    const EXTENSION: Extension;
}

/// Views a point's value as the trait its app type implements.
pub(crate) trait AppPoint: ExtensionPoint {
    type App<'a>: ?Sized + 'a;
    fn cast<'a>(data: &Self::Data, value: &'a dyn Reflect) -> Option<&'a Self::App<'a>>;
}

#[derive(Debug, Clone, Copy, TypePath)]
pub struct SetupPoint;

impl ExtensionPoint for SetupPoint {
    type Data = ReflectAppSetup;
    const EXTENSION: Extension = Extension::Setup;
}

impl AppPoint for SetupPoint {
    type App<'a> = dyn AppSetup + 'a;
    fn cast<'a>(data: &Self::Data, value: &'a dyn Reflect) -> Option<&'a Self::App<'a>> {
        data.get(value)
    }
}

#[derive(Debug, Clone, Copy, TypePath)]
pub struct ViewPoint;

impl ExtensionPoint for ViewPoint {
    type Data = ReflectAppView;
    const EXTENSION: Extension = Extension::View;
}

impl AppPoint for ViewPoint {
    type App<'a> = dyn AppView + 'a;
    fn cast<'a>(data: &Self::Data, value: &'a dyn Reflect) -> Option<&'a Self::App<'a>> {
        data.get(value)
    }
}

#[derive(Debug, Clone, Copy, TypePath)]
pub struct TargetPoint;

impl ExtensionPoint for TargetPoint {
    type Data = ReflectAppTarget;
    const EXTENSION: Extension = Extension::Target;
}

impl AppPoint for TargetPoint {
    type App<'a> = dyn AppTarget + 'a;
    fn cast<'a>(data: &Self::Data, value: &'a dyn Reflect) -> Option<&'a Self::App<'a>> {
        data.get(value)
    }
}

#[derive(Debug, Clone, Copy, TypePath)]
pub struct CheckPoint;

impl ExtensionPoint for CheckPoint {
    type Data = ReflectAppCheck;
    const EXTENSION: Extension = Extension::Check;
}

impl AppPoint for CheckPoint {
    type App<'a> = dyn AppCheck + 'a;
    fn cast<'a>(data: &Self::Data, value: &'a dyn Reflect) -> Option<&'a Self::App<'a>> {
        data.get(value)
    }
}

#[derive(Debug, Clone, Copy, TypePath)]
pub struct ActionPoint;

impl ExtensionPoint for ActionPoint {
    type Data = ReflectAppAction;
    const EXTENSION: Extension = Extension::Action;
}

impl AppPoint for ActionPoint {
    type App<'a> = dyn AppAction + 'a;
    fn cast<'a>(data: &Self::Data, value: &'a dyn Reflect) -> Option<&'a Self::App<'a>> {
        data.get(value)
    }
}

pub type AppSetupValue = AppValue<SetupPoint>;
pub type AppViewValue = AppValue<ViewPoint>;
pub type AppTargetValue = AppValue<TargetPoint>;
pub type AppCheckValue = AppValue<CheckPoint>;
pub type AppActionValue = AppValue<ActionPoint>;

/// A value of the app's own type for one extension point `K`, kept as RON text until the
/// script loads.
#[derive(Reflect)]
#[reflect(opaque)]
#[reflect(Clone, Debug, Serialize, Deserialize)]
pub struct AppValue<K: ExtensionPoint> {
    ron: Result<String, String>,
    typed: Option<Typed<K>>,
}

struct Typed<K: ExtensionPoint> {
    value: Arc<dyn Reflect>,
    data: K::Data,
}

// By hand: a derive would ask `K: Clone`, which a marker need not be.
impl<K: ExtensionPoint> Clone for Typed<K> {
    fn clone(&self) -> Self {
        Self {
            value: Arc::clone(&self.value),
            data: self.data.clone(),
        }
    }
}

impl<K: ExtensionPoint> Clone for AppValue<K> {
    fn clone(&self) -> Self {
        Self {
            ron: self.ron.clone(),
            typed: self.typed.clone(),
        }
    }
}

impl<K: ExtensionPoint> fmt::Debug for AppValue<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

// The RON text alone decides equality: an app has one type per extension point.
impl<K: ExtensionPoint> PartialEq for AppValue<K> {
    fn eq(&self, other: &Self) -> bool {
        self.ron == other.ron
    }
}

impl<K: ExtensionPoint> AppValue<K> {
    /// A value reflection cannot write (a field whose type lacks serialization) still works,
    /// but exporting it is an error.
    #[must_use]
    pub fn of<T>(value: T) -> Self
    where
        T: Reflect + GetTypeRegistration + TypePath,
        K::Data: CreateTypeData<T>,
    {
        let mut types = TypeRegistry::new();
        types.register::<T>();
        let ron = write(&types, value.as_partial_reflect())
            .map_err(|error| format!("cannot write {}: {error}", T::short_type_path()));
        Self {
            ron,
            typed: Some(Typed {
                value: Arc::new(value),
                data: <K::Data as CreateTypeData<T>>::create_type_data(()),
            }),
        }
    }

    /// `text` must be one RON value; whitespace and comments around it are dropped.
    ///
    /// # Errors
    ///
    /// Why `text` is not one RON value.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let raw = RawValue::from_ron(text).map_err(|error| error.to_string())?;
        Ok(Self::raw(raw))
    }

    fn raw(raw: &RawValue) -> Self {
        Self {
            ron: Ok(raw.trim().get_ron().to_owned()),
            typed: None,
        }
    }

    /// # Errors
    ///
    /// Why [`AppValue::of`] could not write the value.
    pub fn ron(&self) -> Result<&str, &str> {
        self.ron.as_deref().map_err(String::as_str)
    }

    #[must_use]
    pub fn value(&self) -> Option<&dyn Reflect> {
        self.typed.as_ref().map(|typed| &*typed.value)
    }

    pub(crate) fn from_typed(types: &TypeRegistry, value: Box<dyn Reflect>, data: K::Data) -> Self {
        let ron = write(types, value.as_partial_reflect())
            .map_err(|error| format!("cannot write {}: {error}", value.reflect_short_type_path()));
        Self {
            ron,
            typed: Some(Typed {
                value: Arc::from(value),
                data,
            }),
        }
    }

    /// Calls `act` with the value as its app trait, typing it against `world` first if the
    /// script has not. `world` is handed on to `act`.
    pub(crate) fn typed_in<W: Deref<Target = World>, R>(
        &self,
        world: W,
        act: impl for<'a> FnOnce(&'a K::App<'a>, W) -> R,
    ) -> Result<R, String>
    where
        K: AppPoint,
    {
        let typed = if let Some(typed) = &self.typed {
            Cow::Borrowed(typed)
        } else {
            let registry = world.get_resource::<AppTypeRegistry>().ok_or_else(|| {
                format!(
                    "the {} `{self}` cannot be read: the app has no type registry",
                    K::EXTENSION
                )
            })?;
            let (_, typed) = self
                .read_typed(&registry.read())
                .map_err(|problem| problem.message())?;
            Cow::Owned(typed)
        };
        let app = K::cast(&typed.data, &*typed.value)
            .ok_or_else(|| format!("`{self}` is not an `{}`", K::EXTENSION.trait_name()))?;
        Ok(act(app, world))
    }

    pub(crate) fn type_against(&mut self, types: &TypeRegistry) -> Result<(), Problem> {
        if self.typed.is_some() {
            return Ok(());
        }
        let (written, built) = self.read_typed(types)?;
        self.ron = Ok(written);
        self.typed = Some(built);
        Ok(())
    }

    /// The value read from its text, and that text written back.
    fn read_typed(&self, types: &TypeRegistry) -> Result<(String, Typed<K>), Problem> {
        let extension = K::EXTENSION;
        let registration = registration::<K>(types)?;
        let text = self
            .ron
            .as_deref()
            .map_err(|reason| Problem::Other(reason.clone()))?;
        let type_name = registration.type_info().type_path_table().short_path();
        let bad = |message: String| Problem::BadAppValue {
            extension,
            written: text.to_owned(),
            type_name,
            message,
            variants: describe(registration)
                .variants
                .iter()
                .map(AppVariant::form)
                .collect(),
        };
        let read = ron_options()
            .from_str_seed(text, TypedReflectDeserializer::new(registration, types))
            .map_err(|error| {
                let message = without_stack(&error.code.to_string()).to_owned();
                // `span.start` is the token before the mistake, not the mistake.
                let at_name = error.span.end.line == 1 && error.span.end.col == 1;
                bad(explain_app(message, registration, text, at_name))
            })?;
        let from = registration.data::<ReflectFromReflect>().ok_or_else(|| {
            Problem::Other(format!(
                "`{type_name}` cannot be built from reflection; keep `FromReflect`, which `#[derive(Reflect)]` gives"
            ))
        })?;
        // What the deserializer accepts may still leave a field out.
        let mut value = from
            .from_reflect(read.as_ref())
            .ok_or_else(|| bad("a field is missing or does not fit".to_owned()))?;
        type_targets_within(value.as_partial_reflect_mut(), types)?;
        let data = registration
            .data::<K::Data>()
            .cloned()
            .ok_or(Problem::NoAppType(extension))?;
        let ron = write(types, value.as_partial_reflect()).map_err(|error| {
            Problem::Other(format!("cannot write `{text}` back as RON: {error}"))
        })?;
        Ok((
            ron,
            Typed {
                value: Arc::from(value),
                data,
            },
        ))
    }
}

impl<K: ExtensionPoint> fmt::Display for AppValue<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.ron {
            Ok(text) => f.write_str(text),
            Err(reason) => write!(f, "<{reason}>"),
        }
    }
}

impl<K: ExtensionPoint> Serialize for AppValue<K> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = self.ron().map_err(serde::ser::Error::custom)?;
        RawValue::from_ron(text)
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

impl<'de, K: ExtensionPoint> Deserialize<'de> for AppValue<K> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        Ok(Self::raw(&raw))
    }
}

fn type_targets_within(
    value: &mut dyn PartialReflect,
    types: &TypeRegistry,
) -> Result<(), Problem> {
    if let Some(target) = value.try_downcast_mut::<Target>() {
        return target.type_against(types);
    }
    match value.reflect_mut() {
        ReflectMut::Struct(fields) => {
            for index in 0..fields.field_len() {
                if let Some(field) = fields.field_at_mut(index) {
                    type_targets_within(field, types)?;
                }
            }
        }
        ReflectMut::TupleStruct(fields) => {
            for index in 0..fields.field_len() {
                if let Some(field) = fields.field_mut(index) {
                    type_targets_within(field, types)?;
                }
            }
        }
        ReflectMut::Tuple(fields) => {
            for index in 0..fields.field_len() {
                if let Some(field) = fields.field_mut(index) {
                    type_targets_within(field, types)?;
                }
            }
        }
        ReflectMut::Enum(variant) => {
            for index in 0..variant.field_len() {
                if let Some(field) = variant.field_at_mut(index) {
                    type_targets_within(field, types)?;
                }
            }
        }
        ReflectMut::List(items) => {
            for index in 0..items.len() {
                if let Some(item) = items.get_mut(index) {
                    type_targets_within(item, types)?;
                }
            }
        }
        ReflectMut::Array(items) => {
            for index in 0..items.len() {
                if let Some(item) = items.get_mut(index) {
                    type_targets_within(item, types)?;
                }
            }
        }
        ReflectMut::Map(entries) => {
            let mut wrong = Vec::new();
            entries.retain(&mut |key, value| {
                wrong.extend(check_targets(key, types).err());
                wrong.extend(type_targets_within(value, types).err());
                true
            });
            first_by_message(wrong)?;
        }
        ReflectMut::Set(items) => first_by_message(
            items
                .iter()
                .filter_map(|item| check_targets(item, types).err()),
        )?,
        ReflectMut::Opaque(_) => {}
    }
    Ok(())
}

/// For map keys and set items, which cannot change in place. Copy only a `Target`: Bevy panics
/// on a `to_dynamic` copy of a set or map that holds one.
fn check_targets(value: &dyn PartialReflect, types: &TypeRegistry) -> Result<(), Problem> {
    if let Some(target) = value.try_downcast_ref::<Target>() {
        return target.clone().type_against(types);
    }
    let parts: Vec<&dyn PartialReflect> = match value.reflect_ref() {
        ReflectRef::Struct(fields) => (0..fields.field_len())
            .filter_map(|index| fields.field_at(index))
            .collect(),
        ReflectRef::TupleStruct(fields) => (0..fields.field_len())
            .filter_map(|index| fields.field(index))
            .collect(),
        ReflectRef::Tuple(fields) => (0..fields.field_len())
            .filter_map(|index| fields.field(index))
            .collect(),
        ReflectRef::Enum(variant) => (0..variant.field_len())
            .filter_map(|index| variant.field_at(index))
            .collect(),
        ReflectRef::List(items) => items.iter().collect(),
        ReflectRef::Array(items) => items.iter().collect(),
        ReflectRef::Map(entries) => {
            return first_by_message(
                entries
                    .iter()
                    .flat_map(<[_; 2]>::from)
                    .filter_map(|part| check_targets(part, types).err()),
            );
        }
        ReflectRef::Set(items) => {
            return first_by_message(
                items
                    .iter()
                    .filter_map(|item| check_targets(item, types).err()),
            );
        }
        ReflectRef::Opaque(_) => Vec::new(),
    };
    parts
        .into_iter()
        .try_for_each(|part| check_targets(part, types))
}

/// Never hash order.
fn first_by_message(problems: impl IntoIterator<Item = Problem>) -> Result<(), Problem> {
    problems
        .into_iter()
        .min_by_key(Problem::message)
        .map_or(Ok(()), Err)
}

/// `at_name`: the mistake is where the name of the whole value goes.
fn explain_app(
    message: String,
    registration: &TypeRegistration,
    written: &str,
    at_name: bool,
) -> String {
    let variants = describe(registration).variants;
    // A variant without fields is a whole value as written.
    let example = variants
        .iter()
        .find(|variant| variant.fields.is_empty())
        .or_else(|| variants.first());
    let examples = Examples {
        before_name: if !at_name && takes_target(registration.type_info(), written) {
            TARGET_FORM
        } else {
            ""
        },
        // Further in, the app's own variants cannot stand.
        name: at_name.then(|| example.map_or("Ready", |variant| &variant.name)),
        text: "Alpha",
    };
    explain_message(message, &examples)
}

/// Whether the variant `written` starts with holds a `Target` at any depth.
fn takes_target(info: &TypeInfo, written: &str) -> bool {
    let TypeInfo::Enum(info) = info else {
        return false;
    };
    written
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .and_then(|name| info.variant(name))
        .is_some_and(|variant| variant_holds_target(variant, &mut Vec::new()))
}

fn variant_holds_target(variant: &VariantInfo, seen: &mut Vec<TypeId>) -> bool {
    match variant {
        VariantInfo::Struct(fields) => fields
            .iter()
            .any(|field| holds_target(field.type_info(), seen)),
        VariantInfo::Tuple(fields) => fields
            .iter()
            .any(|field| holds_target(field.type_info(), seen)),
        VariantInfo::Unit(_) => false,
    }
}

fn holds_target(info: Option<&TypeInfo>, seen: &mut Vec<TypeId>) -> bool {
    let Some(info) = info else {
        return false;
    };
    if info.is::<Target>() {
        return true;
    }
    // A type may hold itself, as a tree of its own `Vec` does.
    if seen.contains(&info.type_id()) {
        return false;
    }
    seen.push(info.type_id());
    match info {
        TypeInfo::Struct(fields) => fields
            .iter()
            .any(|field| holds_target(field.type_info(), seen)),
        TypeInfo::TupleStruct(fields) => fields
            .iter()
            .any(|field| holds_target(field.type_info(), seen)),
        TypeInfo::Tuple(fields) => fields
            .iter()
            .any(|field| holds_target(field.type_info(), seen)),
        TypeInfo::List(list) => holds_target(list.item_info(), seen),
        TypeInfo::Array(array) => holds_target(array.item_info(), seen),
        TypeInfo::Map(map) => {
            holds_target(map.key_info(), seen) || holds_target(map.value_info(), seen)
        }
        TypeInfo::Enum(variants) => variants
            .iter()
            .any(|variant| variant_holds_target(variant, seen)),
        // `SetInfo` has no item `TypeInfo`: a `Target` inside a set item goes unseen.
        TypeInfo::Set(_) | TypeInfo::Opaque(_) => false,
    }
}

/// Drops the ``(stack: `..`)`` Bevy's reflection adds in debug builds.
fn without_stack(message: &str) -> &str {
    message
        .rfind(" (stack: ")
        .and_then(|at| message.get(..at))
        .unwrap_or(message)
}

fn write(types: &TypeRegistry, value: &dyn PartialReflect) -> Result<String, ron::Error> {
    ron::to_string(&TypedReflectSerializer::new(value, types))
}

pub(crate) fn registration<K: ExtensionPoint>(
    types: &TypeRegistry,
) -> Result<&TypeRegistration, Problem> {
    let mut found: Vec<&TypeRegistration> = types
        .iter()
        .filter(|registration| registration.data::<K::Data>().is_some())
        .collect();
    // Never hash order.
    found.sort_by_key(|registration| registration.type_info().type_path());
    match found.as_slice() {
        [] => Err(Problem::NoAppType(K::EXTENSION)),
        [one] => Ok(one),
        several => Err(Problem::SeveralAppTypes {
            extension: K::EXTENSION,
            types: several
                .iter()
                .map(|registration| registration.type_info().type_path().to_owned())
                .collect(),
        }),
    }
}

/// # Errors
///
/// When more than one type is registered for it, naming them.
pub(crate) fn data_in<K: ExtensionPoint>(world: &World) -> Result<Option<K::Data>, String> {
    let Some(registry) = world.get_resource::<AppTypeRegistry>() else {
        return Ok(None);
    };
    let types = registry.read();
    match registration::<K>(&types) {
        Ok(registration) => Ok(registration.data::<K::Data>().cloned()),
        Err(Problem::NoAppType(_)) => Ok(None),
        Err(problem) => Err(problem.message()),
    }
}

pub(crate) const NO_CUSTOM_TARGET: &str = "custom targets are no longer looked up by \
    resolver name: declare the app's targets as one enum with `#[derive(Reflect)]` and \
    `#[reflect(AppTarget)]`, and write one as `App(..)`, such as `MoveTo(App(Station(\"Alpha\")))`";

pub(crate) fn capture_setup(
    world: &mut World,
    dir: &Path,
    stem: &str,
) -> Result<Option<Setup>, String> {
    let Some(data) = data_in::<SetupPoint>(world)? else {
        return Ok(None);
    };
    let Some(captured) = call_app(format_args!("the app setup's `capture`"), || {
        data.capture(world, dir, stem)
    })??
    else {
        return Ok(None);
    };
    let Some(registry) = world.get_resource::<AppTypeRegistry>() else {
        return Ok(None);
    };
    let value = AppValue::from_typed(&registry.read(), captured, data);
    Ok(Some(Setup::App(value)))
}

pub(crate) fn current_view(world: &World) -> Result<Option<View>, String> {
    let Some(data) = data_in::<ViewPoint>(world)? else {
        return Ok(None);
    };
    let current = call_app(format_args!("the app view's `current`"), || {
        data.current(world)
    })?;
    let (Some(current), Some(registry)) = (current, world.get_resource::<AppTypeRegistry>()) else {
        return Ok(None);
    };
    let value = AppValue::from_typed(&registry.read(), current, data);
    Ok(Some(View::App(value)))
}

pub(crate) fn app_target_at(world: &World, position: Vec2) -> Option<Target> {
    let data = data_in::<TargetPoint>(world).ok()??;
    let found = call_app(format_args!("the app target's `at`"), || {
        data.at(world, position)
    })
    .unwrap_or_else(|error| {
        bevy::log::warn!("{error}; no app target is read there");
        None
    })?;
    let registry = world.get_resource::<AppTypeRegistry>()?;
    let value = AppValue::from_typed(&registry.read(), found, data);
    Some(Target::App(value))
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppType {
    pub type_path: String,
    pub short_type_path: String,
    pub variants: Vec<AppVariant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppVariant {
    pub name: String,
    pub named_fields: bool,
    pub fields: Vec<AppField>,
}

impl AppVariant {
    #[must_use]
    pub fn form(&self) -> String {
        if self.fields.is_empty() {
            return self.name.clone();
        }
        let fields: Vec<String> = self
            .fields
            .iter()
            .map(|field| match (&field.name, self.named_fields) {
                (Some(name), true) => format!("{name}: {}", field.short_type_path),
                _ => field.short_type_path.clone(),
            })
            .collect();
        format!("{}({})", self.name, fields.join(", "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppField {
    pub name: Option<String>,
    pub type_path: String,
    pub short_type_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeveralAppTypes {
    pub extension: Extension,
    pub types: Vec<String>,
}

impl fmt::Display for SeveralAppTypes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&several_message(self.extension, &self.types))
    }
}

impl core::error::Error for SeveralAppTypes {}

/// # Errors
///
/// [`SeveralAppTypes`] when more than one type does.
pub fn app_type(
    types: &TypeRegistry,
    extension: Extension,
) -> Result<Option<AppType>, SeveralAppTypes> {
    fn of<K: ExtensionPoint>(types: &TypeRegistry) -> Result<Option<AppType>, SeveralAppTypes> {
        match registration::<K>(types) {
            Ok(registration) => Ok(Some(describe(registration))),
            Err(Problem::SeveralAppTypes { extension, types }) => {
                Err(SeveralAppTypes { extension, types })
            }
            Err(_) => Ok(None),
        }
    }
    match extension {
        Extension::Setup => of::<SetupPoint>(types),
        Extension::View => of::<ViewPoint>(types),
        Extension::Target => of::<TargetPoint>(types),
        Extension::Check => of::<CheckPoint>(types),
        Extension::Action => of::<ActionPoint>(types),
    }
}

fn describe(registration: &TypeRegistration) -> AppType {
    let info = registration.type_info();
    let variants = match info {
        TypeInfo::Enum(variants) => variants.iter().map(describe_variant).collect(),
        _ => Vec::new(),
    };
    AppType {
        type_path: info.type_path().to_owned(),
        short_type_path: info.type_path_table().short_path().to_owned(),
        variants,
    }
}

fn describe_variant(variant: &VariantInfo) -> AppVariant {
    let (named_fields, fields) = match variant {
        VariantInfo::Struct(fields) => (
            true,
            fields
                .iter()
                .map(|field| AppField {
                    name: Some(field.name().to_owned()),
                    type_path: field.type_path().to_owned(),
                    short_type_path: field.ty().short_path().to_owned(),
                })
                .collect(),
        ),
        VariantInfo::Tuple(fields) => (
            false,
            fields
                .iter()
                .map(|field| AppField {
                    name: None,
                    type_path: field.type_path().to_owned(),
                    short_type_path: field.ty().short_path().to_owned(),
                })
                .collect(),
        ),
        VariantInfo::Unit(_) => (false, Vec::new()),
    };
    AppVariant {
        name: variant.name().to_owned(),
        named_fields,
        fields,
    }
}
