//! Protocol 777 property codecs for Brigadier numeric bounds and string modes.

use super::{ArgumentTypeInfo, ArgumentUtils};
use crate::{
    command_args::{Argument, Reader, Result},
    command_exec::{
        core::BrigadierExceptions,
        functions::{java_double, java_float},
    },
    protocol::{put_varint, varint},
};
use serde_json::{Map, Value, json};
use std::io::{self, Read};

macro_rules! numeric_info {
    ($name:ident, $number:ty, $unbounded_min:expr, $key:literal, $read:ident, $low:ident, $high:ident, $text:expr) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name {
            pub min: $number,
            pub max: $number,
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    min: $unbounded_min,
                    max: <$number>::MAX,
                }
            }
        }

        impl Argument for $name {
            type Output = $number;
            fn parse(&self, reader: &mut Reader<'_>) -> Result<$number> {
                let start = reader.offset();
                let value = reader.$read()?;
                let (error, bound) = if value < self.min {
                    (BrigadierExceptions::$low, self.min)
                } else if value > self.max {
                    (BrigadierExceptions::$high, self.max)
                } else {
                    return Ok(value);
                };
                reader.reset(start);
                Err(error.error(reader, vec![($text)(value), ($text)(bound)]))
            }
        }

        impl ArgumentTypeInfo for $name {
            type Argument = Self;
            type Context = ();

            fn unpack(argument: &Self) -> Self {
                *argument
            }
            fn instantiate(&self, _: &()) -> Self {
                *self
            }

            fn write_properties(&self, output: &mut Vec<u8>) {
                let has_min = self.min != $unbounded_min;
                let has_max = self.max != <$number>::MAX;
                output.push(ArgumentUtils::number_flags(has_min, has_max));
                if has_min {
                    output.extend(self.min.to_be_bytes());
                }
                if has_max {
                    output.extend(self.max.to_be_bytes());
                }
            }

            fn read_properties(input: &mut &[u8]) -> io::Result<Self> {
                let mut rest = *input;
                let mut flags = [0];
                rest.read_exact(&mut flags)?;
                let mut read = || {
                    let mut bytes = [0; std::mem::size_of::<$number>()];
                    rest.read_exact(&mut bytes)?;
                    Ok::<_, io::Error>(<$number>::from_be_bytes(bytes))
                };
                let min = if ArgumentUtils::number_has_min(flags[0]) {
                    read()?
                } else {
                    $unbounded_min
                };
                let max = if ArgumentUtils::number_has_max(flags[0]) {
                    read()?
                } else {
                    <$number>::MAX
                };
                *input = rest;
                Ok(Self { min, max })
            }

            fn json_properties(&self) -> Map<String, Value> {
                let mut properties = Map::new();
                if self.min != $unbounded_min {
                    properties.insert("min".into(), number_json(($text)(self.min)));
                }
                if self.max != <$number>::MAX {
                    properties.insert("max".into(), number_json(($text)(self.max)));
                }
                properties
            }

            fn parser_key(&self) -> &'static str {
                $key
            }
        }
    };
}

numeric_info!(
    DoubleArgumentInfo,
    f64,
    -f64::MAX,
    "brigadier:double",
    read_double,
    DoubleTooLow,
    DoubleTooHigh,
    java_double
);
numeric_info!(
    FloatArgumentInfo,
    f32,
    -f32::MAX,
    "brigadier:float",
    read_float,
    FloatTooLow,
    FloatTooHigh,
    java_float
);
numeric_info!(
    IntegerArgumentInfo,
    i32,
    i32::MIN,
    "brigadier:integer",
    read_int,
    IntegerTooLow,
    IntegerTooHigh,
    |value: i32| value.to_string()
);
numeric_info!(
    LongArgumentInfo,
    i64,
    i64::MIN,
    "brigadier:long",
    read_long,
    LongTooLow,
    LongTooHigh,
    |value: i64| value.to_string()
);

fn number_json(text: String) -> Value {
    // Non-finite IEEE values remain available on the wire. JSON has no
    // numeric representation for those values.
    text.parse::<serde_json::Number>()
        .map_or(Value::Null, Value::Number)
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StringArgumentSerializer {
    SingleWord = 0,
    QuotablePhrase = 1,
    GreedyPhrase = 2,
}

impl Argument for StringArgumentSerializer {
    type Output = String;
    fn parse(&self, reader: &mut Reader<'_>) -> Result<String> {
        match self {
            Self::SingleWord => Ok(reader.read_unquoted().into()),
            Self::QuotablePhrase => reader.read_string(),
            Self::GreedyPhrase => {
                let value = reader.remaining();
                reader.reset(reader.input().len());
                Ok(value.into())
            }
        }
    }
}

impl ArgumentTypeInfo for StringArgumentSerializer {
    type Argument = Self;
    type Context = ();

    fn unpack(argument: &Self) -> Self {
        *argument
    }
    fn instantiate(&self, _: &()) -> Self {
        *self
    }

    fn write_properties(&self, output: &mut Vec<u8>) {
        put_varint(output, *self as usize);
    }

    fn read_properties(input: &mut &[u8]) -> io::Result<Self> {
        let mut rest = *input;
        let mode = match varint(&mut rest, 5)? {
            0 => Self::SingleWord,
            1 => Self::QuotablePhrase,
            2 => Self::GreedyPhrase,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unknown Brigadier string mode",
                ));
            }
        };
        *input = rest;
        Ok(mode)
    }

    fn json_properties(&self) -> Map<String, Value> {
        let mode = match self {
            Self::SingleWord => "word",
            Self::QuotablePhrase => "phrase",
            Self::GreedyPhrase => "greedy",
        };
        Map::from_iter([("type".into(), json!(mode))])
    }

    fn parser_key(&self) -> &'static str {
        "brigadier:string"
    }
}
