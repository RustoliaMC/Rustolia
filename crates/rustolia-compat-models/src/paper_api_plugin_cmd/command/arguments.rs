use super::super::datacomponent::{BlockData, ItemStack};
use super::super::{Component, Key};
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::marker::PhantomData;
use std::pin::Pin;

#[derive(Clone, Copy, Debug)]
pub struct StringReader<'a> {
    input: &'a str,
    cursor: usize,
}

impl<'a> StringReader<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, cursor: 0 }
    }

    pub fn input(&self) -> &'a str {
        self.input
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn remaining(&self) -> &'a str {
        &self.input[self.cursor..]
    }

    pub fn set_cursor(&mut self, cursor: usize) -> Result<(), CommandSyntaxError> {
        if self.input.is_char_boundary(cursor) {
            self.cursor = cursor;
            Ok(())
        } else {
            Err(CommandSyntaxError::new("Invalid reader cursor").at(self.cursor))
        }
    }

    pub fn peek(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    pub fn read(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.cursor += ch.len_utf8();
        Some(ch)
    }

    pub fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(brigadier_whitespace) {
            self.read();
        }
    }

    pub fn read_unquoted_string(&mut self) -> &'a str {
        let start = self.cursor;
        while self
            .peek()
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || "_-.+".contains(ch))
        {
            self.read();
        }
        &self.input[start..self.cursor]
    }

    pub fn read_string(&mut self) -> Result<String, CommandSyntaxError> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return Ok(self.read_unquoted_string().into());
        };
        self.read();
        let mut output = String::new();
        while let Some(ch) = self.read() {
            match ch {
                ch if ch == quote => return Ok(output),
                '\\' => match self.read() {
                    Some(escaped) if escaped == quote || escaped == '\\' => output.push(escaped),
                    Some(escaped) => {
                        self.cursor -= escaped.len_utf8();
                        return Err(CommandSyntaxError::new("Invalid escape in quoted string")
                            .at(self.cursor));
                    }
                    None => break,
                },
                _ => output.push(ch),
            }
        }
        Err(CommandSyntaxError::new("Unclosed quoted string").at(self.cursor))
    }

    pub fn read_remaining(&mut self) -> &'a str {
        let rest = self.remaining();
        self.cursor = self.input.len();
        rest
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Suggestions {
    pub start: usize,
    pub values: BTreeSet<String>,
}

pub struct SuggestionsBuilder<'a> {
    input: &'a str,
    suggestions: Suggestions,
}

impl<'a> SuggestionsBuilder<'a> {
    pub fn new(input: &'a str, start: usize) -> Result<Self, CommandSyntaxError> {
        if !input.is_char_boundary(start) {
            return Err(CommandSyntaxError::new("Invalid suggestion offset"));
        }
        Ok(Self {
            input,
            suggestions: Suggestions {
                start,
                values: BTreeSet::new(),
            },
        })
    }

    pub fn input(&self) -> &'a str {
        self.input
    }
    pub fn remaining(&self) -> &'a str {
        &self.input[self.suggestions.start..]
    }
    pub fn create_offset(&self, start: usize) -> Result<Self, CommandSyntaxError> {
        Self::new(self.input, start)
    }
    pub fn suggest(&mut self, value: impl Into<String>) {
        let value = value.into();
        if value != self.remaining() {
            self.suggestions.values.insert(value);
        }
    }
    pub fn build(self) -> Suggestions {
        self.suggestions
    }
}

pub type SuggestionsFuture<'a> = Pin<Box<dyn Future<Output = Suggestions> + 'a>>;

pub trait ArgumentType<T> {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<T, CommandSyntaxError>;

    fn parse_with_source(
        &self,
        reader: &mut StringReader<'_>,
        _source: &dyn CommandSourceStack,
    ) -> Result<T, CommandSyntaxError> {
        self.parse(reader)
    }

    fn examples(&self) -> Vec<String> {
        Vec::new()
    }

    fn list_suggestions<'a>(
        &'a self,
        _context: &'a CommandContext<'_>,
        builder: SuggestionsBuilder<'a>,
    ) -> SuggestionsFuture<'a> {
        Box::pin(ready(builder.build()))
    }
}

impl<T, F: Fn(&mut StringReader<'_>) -> Result<T, CommandSyntaxError>> ArgumentType<T> for F {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<T, CommandSyntaxError> {
        self(reader)
    }
}

pub trait CustomArgumentType<T, N> {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<T, CommandSyntaxError>;
    fn native_type(&self) -> &dyn ArgumentType<N>;

    fn parse_with_source(
        &self,
        reader: &mut StringReader<'_>,
        _source: &dyn CommandSourceStack,
    ) -> Result<T, CommandSyntaxError> {
        self.parse(reader)
    }

    fn list_suggestions<'a>(
        &'a self,
        _context: &'a CommandContext<'_>,
        builder: SuggestionsBuilder<'a>,
    ) -> SuggestionsFuture<'a> {
        Box::pin(ready(builder.build()))
    }
}

pub trait ConvertedArgumentType<T, N> {
    fn native_type(&self) -> &dyn ArgumentType<N>;
    fn convert(&self, native: N) -> Result<T, CommandSyntaxError>;
    fn convert_with_source(
        &self,
        native: N,
        _source: &dyn CommandSourceStack,
    ) -> Result<T, CommandSyntaxError> {
        self.convert(native)
    }

    fn list_suggestions<'a>(
        &'a self,
        _context: &'a CommandContext<'_>,
        builder: SuggestionsBuilder<'a>,
    ) -> SuggestionsFuture<'a> {
        Box::pin(ready(builder.build()))
    }
}

pub struct CustomArgument<A, N>(pub A, PhantomData<fn() -> N>);

impl<A, N> CustomArgument<A, N> {
    pub fn new(argument: A) -> Self {
        Self(argument, PhantomData)
    }
}

impl<T, N, A: CustomArgumentType<T, N>> ArgumentType<T> for CustomArgument<A, N> {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<T, CommandSyntaxError> {
        self.0.parse(reader)
    }
    fn parse_with_source(
        &self,
        reader: &mut StringReader<'_>,
        source: &dyn CommandSourceStack,
    ) -> Result<T, CommandSyntaxError> {
        self.0.parse_with_source(reader, source)
    }
    fn examples(&self) -> Vec<String> {
        self.0.native_type().examples()
    }
    fn list_suggestions<'a>(
        &'a self,
        context: &'a CommandContext<'_>,
        builder: SuggestionsBuilder<'a>,
    ) -> SuggestionsFuture<'a> {
        self.0.list_suggestions(context, builder)
    }
}

pub struct Converted<A>(pub A);

impl<T, N, A: ConvertedArgumentType<T, N>> CustomArgumentType<T, N> for Converted<A> {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<T, CommandSyntaxError> {
        self.0.convert(self.0.native_type().parse(reader)?)
    }
    fn native_type(&self) -> &dyn ArgumentType<N> {
        self.0.native_type()
    }
    fn parse_with_source(
        &self,
        reader: &mut StringReader<'_>,
        source: &dyn CommandSourceStack,
    ) -> Result<T, CommandSyntaxError> {
        self.0.convert_with_source(
            self.0.native_type().parse_with_source(reader, source)?,
            source,
        )
    }
    fn list_suggestions<'a>(
        &'a self,
        context: &'a CommandContext<'_>,
        builder: SuggestionsBuilder<'a>,
    ) -> SuggestionsFuture<'a> {
        self.0.list_suggestions(context, builder)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedKey<T> {
    pub registry: Key,
    pub key: Key,
    marker: PhantomData<fn() -> T>,
}

impl<T> TypedKey<T> {
    pub fn new(registry: Key, key: Key) -> Self {
        Self {
            registry,
            key,
            marker: PhantomData,
        }
    }
}

pub struct RegistryArgumentExtractor;

impl RegistryArgumentExtractor {
    pub fn typed_key<'a, T: 'static>(
        context: &'a CommandContext<'_>,
        registry: &Key,
        name: &str,
    ) -> Result<&'a TypedKey<T>, CommandSyntaxError> {
        let key = context.argument::<TypedKey<T>>(name)?;
        if &key.registry == registry {
            Ok(key)
        } else {
            Err(CommandSyntaxError::new(format!(
                "{registry} is not the correct registry for {}",
                key.key
            )))
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Axis {
    X,
    Y,
    Z,
}
pub type AxisSet = BTreeSet<Axis>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextColor(pub [u8; 3]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NamedTextColor {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisplaySlot {
    List,
    Sidebar,
    BelowName,
    Team(NamedTextColor),
}

pub type Style = BTreeMap<String, String>;
pub type NativeArgument<T> = Box<dyn ArgumentType<T>>;

macro_rules! vanilla_arguments {
    ($($name:ident($($parameter:ident: $input:ty)?) -> $output:ty;)*) => {
        /// Host factory for Brigadier argument types that require Minecraft services.
        pub trait VanillaArgumentProvider {
            $(fn $name(&self $(, $parameter: $input)?) -> NativeArgument<$output>;)*
        }

        pub struct ArgumentTypes<'a>(pub &'a dyn VanillaArgumentProvider);

        impl ArgumentTypes<'_> {
            $(pub fn $name(&self $(, $parameter: $input)?) -> NativeArgument<$output> {
                self.0.$name($($parameter)?)
            })*
        }
    };
}

vanilla_arguments! {
    entity() -> Box<EntitySelectorArgumentResolver>;
    entities() -> Box<EntitySelectorArgumentResolver>;
    player() -> Box<PlayerSelectorArgumentResolver>;
    players() -> Box<PlayerSelectorArgumentResolver>;
    player_profiles() -> Box<PlayerProfileListResolver>;
    block_position() -> Box<BlockPositionResolver>;
    column_block_position() -> Box<ColumnBlockPositionResolver>;
    block_in_world_predicate() -> Box<dyn BlockInWorldPredicate>;
    fine_position_with_centering(center_integers: bool) -> Box<FinePositionResolver>;
    column_fine_position_with_centering(center_integers: bool) -> Box<ColumnFinePositionResolver>;
    rotation() -> Box<RotationResolver>;
    angle() -> Box<AngleResolver>;
    axes() -> AxisSet;
    block_state() -> BlockData;
    item_stack() -> ItemStack;
    item_stack_predicate() -> Box<dyn ItemStackPredicate>;
    named_color() -> NamedTextColor;
    hex_color() -> TextColor;
    component() -> Component;
    style() -> Style;
    signed_message() -> Box<dyn SignedMessageResolver>;
    scoreboard_display_slot() -> DisplaySlot;
    namespaced_key() -> Key;
}

impl ArgumentTypes<'_> {
    pub fn item_predicate(&self) -> NativeArgument<Box<dyn ItemStackPredicate>> {
        self.item_stack_predicate()
    }

    pub fn fine_position(&self) -> NativeArgument<Box<FinePositionResolver>> {
        self.fine_position_with_centering(false)
    }

    pub fn column_fine_position(&self) -> NativeArgument<Box<ColumnFinePositionResolver>> {
        self.column_fine_position_with_centering(false)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StringArgument {
    Word,
    String,
    Greedy,
}

impl ArgumentType<String> for StringArgument {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<String, CommandSyntaxError> {
        match self {
            Self::Word => Ok(reader.read_unquoted_string().into()),
            Self::String => reader.read_string(),
            Self::Greedy => Ok(reader.read_remaining().into()),
        }
    }
}
