use super::host::check_related;
use super::value::short_type;
use super::{
    EntityAccess, EntityClass, EntityHandle, EntityHost, EntityView, Error, NativeCall, Value,
    contracts,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    Optional,
    Required,
    Range(f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parameter {
    pub java_type: &'static str,
    pub name: &'static str,
    rule: Rule,
}

impl Parameter {
    pub fn allows_null(self) -> bool {
        self.rule == Rule::Optional
    }

    fn validate(self, value: &Value) -> Result<(), Error> {
        if self.allows_null() && *value == Value::Null {
            return Ok(());
        }
        if !matches_type(value, self.java_type) {
            return Err(Error::InvalidArgument(self.name));
        }
        if let Rule::Range(min, max) = self.rule
            && !value.number().is_some_and(|n| (min..=max).contains(&n))
        {
            return Err(Error::InvalidArgument(self.name));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Constant {
    Unit,
    Null,
    Bool(bool),
    Int(i32),
    Enum(&'static str, &'static str),
}

impl Constant {
    fn value(self) -> Value {
        match self {
            Self::Unit => Value::Unit,
            Self::Null => Value::Null,
            Self::Bool(value) => Value::Bool(value),
            Self::Int(value) => Value::Int(value),
            Self::Enum(ty, name) => Value::Enum(ty, name.to_owned()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Behavior {
    Constant(Constant),
    Unsupported(&'static str),
    Read(&'static str),
    Write(&'static str),
    Member(&'static str),
    Adapter,
}

/// A method in a CraftBukkit projection's declared API, including its overload signature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Method {
    pub class: EntityClass,
    pub name: &'static str,
    pub return_type: &'static str,
    pub parameters: &'static [Parameter],
    behavior: Behavior,
    disconnected: Option<Constant>,
}

macro_rules! methods {
    ($list:ident; $($class:ident, $name:literal, $ret:literal, [$(($ty:literal, $arg:literal, $rule:expr)),*], $body:expr, $disconnected:expr;)*) => {
        impl Method {
            pub const $list: &'static [Self] = &[
                $(Self {
                    class: EntityClass::$class,
                    name: $name,
                    return_type: $ret,
                    parameters: &[$(Parameter { java_type: $ty, name: $arg, rule: $rule }),*],
                    behavior: $body,
                    disconnected: $disconnected,
                },)*
            ];
        }
    };
}

include!("method_table.rs");

impl Method {
    pub fn invoke(
        &'static self,
        view: EntityView,
        host: &mut impl EntityHost,
        args: &[Value],
    ) -> Result<Value, Error> {
        view.access(host, |access, handle| {
            if !view.class().is_a(self.class) {
                return Err(Error::WrongClass {
                    expected: self.class,
                    actual: Some(view.class()),
                });
            }
            // Always use the most specific override for the actual entity, even through a base view.
            let class = access
                .identity(handle)
                .and_then(|identity| identity.class)
                .unwrap_or(view.class());
            let method = class
                .method(
                    self.name,
                    &self
                        .parameters
                        .iter()
                        .map(|p| p.java_type)
                        .collect::<Vec<_>>(),
                )
                .unwrap_or(self);
            method.run(access, handle, args)
        })
    }

    fn run(
        &'static self,
        access: &mut dyn EntityAccess,
        handle: EntityHandle,
        args: &[Value],
    ) -> Result<Value, Error> {
        if self.parameters.len() != args.len() {
            return Err(Error::InvalidArgument("argument count"));
        }
        for (&parameter, arg) in self.parameters.iter().zip(args) {
            parameter.validate(arg)?;
        }
        if let Some(default) = self.disconnected
            && !access.read(handle, "hasConnection")?.bool()?
        {
            return Ok(default.value());
        }
        for arg in args {
            validate_handles(access, arg)?;
        }
        let value = if let Some(result) = contracts::execute(self, access, handle, args) {
            result?
        } else {
            match self.behavior {
                Behavior::Constant(value) => value.value(),
                Behavior::Unsupported(message) => return Err(Error::Unsupported(message)),
                Behavior::Read(field) => access.read(handle, field)?,
                Behavior::Write(field) => {
                    let [value] = args else {
                        return Err(Error::InvalidArgument("property value"));
                    };
                    access.write(handle, field, value.clone())?;
                    Value::Unit
                }
                Behavior::Member(member) => {
                    access.call(handle, NativeCall::Member(member), args)?
                }
                Behavior::Adapter => access.call(handle, NativeCall::Adapter(self), args)?,
            }
        };

        if matches_type(&value, self.return_type)
            || (value == Value::Null && !is_primitive(self.return_type))
        {
            validate_handles(access, &value)?;
            Ok(value)
        } else {
            Err(Error::InvalidResult(self.return_type))
        }
    }
}

fn validate_handles(access: &dyn EntityAccess, value: &Value) -> Result<(), Error> {
    match value {
        Value::Entity(entity) => check_related(access, *entity),
        Value::List(values) => values
            .iter()
            .try_for_each(|value| validate_handles(access, value)),
        Value::Map(entries) => entries.iter().try_for_each(|(key, value)| {
            validate_handles(access, key)?;
            validate_handles(access, value)
        }),
        Value::Object { fields, .. } => fields
            .iter()
            .try_for_each(|(_, value)| validate_handles(access, value)),
        _ => Ok(()),
    }
}

fn is_primitive(ty: &str) -> bool {
    matches!(
        ty,
        "void" | "boolean" | "byte" | "char" | "short" | "int" | "long" | "float" | "double"
    )
}

fn matches_type(value: &Value, ty: &str) -> bool {
    let ty = ty.trim().strip_prefix("? extends ").unwrap_or(ty.trim());
    if let Some(item_type) = ty.strip_suffix("[]") {
        return (item_type == "byte" && matches!(value, Value::Bytes(_)))
            || matches!(value, Value::List(items) if items.iter().all(|item| matches_type(item, item_type)));
    }
    if let Some((container, elements)) = ty.split_once('<') {
        let elements = elements.strip_suffix('>').unwrap_or(elements);
        return match (short_type(container), value) {
            ("List" | "Set" | "Collection" | "Iterable", Value::List(items)) => {
                items.iter().all(|item| matches_type(item, elements))
            }
            ("Map", Value::Map(entries)) => split_types(elements).is_some_and(|(keys, values)| {
                entries
                    .iter()
                    .all(|(key, value)| matches_type(key, keys) && matches_type(value, values))
            }),
            (_, Value::Object { class, .. }) => class == ty || class == container,
            _ => false,
        };
    }
    match (short_type(ty), value) {
        ("void", Value::Unit)
        | ("boolean" | "Boolean", Value::Bool(_))
        | ("byte" | "Byte", Value::Byte(_))
        | ("short" | "Short", Value::Short(_))
        | ("int" | "Integer", Value::Int(_))
        | ("long" | "Long", Value::Long(_))
        | ("float" | "Float", Value::Float(_))
        | ("double" | "Double", Value::Double(_))
        | ("char" | "Character", Value::Char(_))
        | ("String", Value::String(_))
        | ("UUID", Value::Uuid(_))
        | ("Location", Value::Location(_))
        | ("Vector", Value::Vector(_))
        | ("DyeColor", Value::Color(_))
        | ("Color", Value::ArgbColor(_))
        | ("T" | "Object" | "?", _) => true,
        (
            "Entity" | "LivingEntity" | "Player" | "AnimalTamer" | "ProjectileSource"
            | "ZombieVillager" | "HumanEntity" | "Boat" | "Item",
            Value::Entity(_),
        ) => true,
        (
            "NamespacedKey" | "Key" | "Variant" | "SoundVariant" | "Profession" | "Type" | "Art"
            | "Sound" | "PotionEffectType",
            Value::Key(_),
        ) => true,
        (_, Value::Enum(class, _)) => ty == *class || short_type(ty) == short_type(class),
        (_, Value::Object { class, .. }) => {
            !is_primitive(ty) && (ty == class || short_type(ty) == short_type(class))
        }
        _ => false,
    }
}

fn split_types(types: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (index, character) in types.char_indices() {
        match character {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => return Some((&types[..index], &types[index + 1..])),
            _ => {}
        }
    }
    None
}
